//! What reading the description of a module asks of the heap (`spec/box-contract.md`, section
//! 4): it follows what the module gives, never what it announces, in every list it reads, and
//! stays within the factor of the description's bytes the specification states, derived from
//! the reader's structures, at the largest description and for one byte more; and what a
//! description makes a box hold, as its counts, the engine block and the precision give it,
//! each term measured, and the blocks driving its parameters refilled without the heap.

#![forbid(unsafe_code)]

/// Counts the heap operations and bytes of these tests.
#[global_allocator]
static ALLOCATOR: audio_testkit::CountingAllocator = audio_testkit::CountingAllocator;

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::borrow::Cow;
    use alloc::collections::BTreeMap;
    use core::mem::{MaybeUninit, size_of, size_of_val};
    use core::ptr::NonNull;

    use audio_core::host::{
        BUFFER_ALIGNMENT, BufferRun, DESCRIPTION_BYTES_MAX, DescribedParam, DescribedPort,
        Description, Fault, Field, Header, Inputs, Outputs, PORTS_MAX, Part, Window,
    };
    use audio_core::{
        AlgorithmVersion, Binary32, Binary64, Block, BoxInstance, BoxMode, Capability, Create,
        Driven, DrivenValues, Driving, ENGINE_BLOCKS, ExecutionMode, Node, NodeId, Object,
        ObjectSpec, ParamSpec, ParamValues, Patch, Plan, PortSpec, Sample, SampleRate, Spec,
        Values,
    };
    use audio_testkit::matrix::ENGINE_BLOCK_SIZES;
    use audio_testkit::{heap_bytes_during, heap_operations_during, heap_reserved_during};

    /// A description up to its inlets: version 1, live-capable, no instantaneous response, a
    /// name and a description of one byte.
    const START: [u8; 16] = [1, 0, 0, 0, 0, 0, 1, 0, 0, 0, b'n', 1, 0, 0, 0, b'd'];

    /// A list of a description, each read by the same reader of a counted list.
    #[derive(Debug, Clone, Copy)]
    enum List {
        /// The inlets.
        Inlets,
        /// The outlets.
        Outlets,
        /// The parameters.
        Params,
        /// The capabilities, of which only one may be given: one code is known, and a list
        /// holds each once.
        Capabilities,
    }

    impl List {
        /// The lists before this one, each announcing none.
        const fn before(self) -> usize {
            match self {
                Self::Inlets => 0,
                Self::Outlets => 1,
                Self::Params => 2,
                Self::Capabilities => 3,
            }
        }

        /// The bytes of item `index`, whose name is unique.
        fn item(self, index: u32) -> Vec<u8> {
            let mut item = vec![];
            if matches!(self, Self::Capabilities) {
                item.push(0);
                return item;
            }
            item.extend([4, 0, 0, 0]);
            item.extend(format!("{index:04}").as_bytes());
            item.extend([1, 0, 0, 0, b'x']);
            if matches!(self, Self::Params) {
                for value in [0.0_f64, 0.0_f64, 1.0_f64] {
                    item.extend(value.to_bits().to_le_bytes());
                }
                // Stepped, the kind of fewest bytes.
                item.push(1);
            } else {
                item.push(0);
            }
            item
        }

        /// The field a description cut before item `index` refuses.
        const fn cut(self, index: u32) -> Field {
            match self {
                Self::Inlets => Field::Inlet {
                    index,
                    part: Part::Name,
                },
                Self::Outlets => Field::Outlet {
                    index,
                    part: Part::Name,
                },
                Self::Params => Field::Param {
                    index,
                    part: Part::Name,
                },
                Self::Capabilities => Field::Capability { index },
            }
        }
    }

    /// Reads a description whose list `list` announces `announced` items and gives `given`
    /// of them, fewer, and returns the bytes it asked the heap for, what it released
    /// included, the refusal being the cut before item `given`.
    fn reserved(list: List, announced: u32, given: u32) -> usize {
        let mut bytes = START.to_vec();
        for _ in 0..list.before() {
            bytes.extend(0_u32.to_le_bytes());
        }
        bytes.extend(announced.to_le_bytes());
        for index in 0..given {
            bytes.extend(list.item(index));
        }
        let (refused, count) = heap_reserved_during(|| Description::read(&bytes).err())
            .expect("the counting allocator is installed");
        assert_eq!(
            refused.map(|error| (error.field, error.fault)),
            Some((list.cut(given), Fault::Truncated)),
            "{list:?}: {given} given of {announced}"
        );
        count
    }

    #[test]
    fn asks_the_heap_for_the_items_read_never_for_those_announced() {
        for (list, given) in [
            (List::Inlets, 1_000),
            (List::Outlets, 1_000),
            (List::Params, 1_000),
            (List::Capabilities, 1),
        ] {
            let largest = if matches!(list, List::Inlets | List::Outlets) {
                65_536
            } else {
                u32::MAX
            };
            for announced in [1, 1_001, largest] {
                assert_eq!(
                    reserved(list, announced, 0),
                    0,
                    "{list:?}: {announced} announced, none given"
                );
            }
            let read = reserved(list, given + 1, given);
            assert!(read > 0, "the control: reading {list:?} uses the heap");
            for announced in [given + 64, 65_536, largest] {
                assert_eq!(
                    reserved(list, announced, given),
                    read,
                    "{list:?}: {announced} announced"
                );
            }
        }
    }

    #[test]
    fn refuses_more_ports_than_the_limit_before_any_is_read() {
        for announced in [65_537, u32::MAX] {
            let mut bytes = START.to_vec();
            bytes.extend(announced.to_le_bytes());
            for index in 0..1_000 {
                bytes.extend(List::Inlets.item(index));
            }
            let (refused, count) = heap_reserved_during(|| Description::read(&bytes).err())
                .expect("the counting allocator is installed");
            assert_eq!(
                (refused.map(|error| (error.field, error.fault)), count),
                (
                    Some((Field::Inlets, Fault::TooMany { count: announced })),
                    0
                ),
                "{announced} announced"
            );
        }
    }

    /// The specification, whose section 4 states the factor.
    const SPEC: &str = include_str!("../../../spec/box-contract.md");

    /// The fewest bytes a port takes in a description: a name and a description text after
    /// their 32-bit lengths, each of a byte at least, since neither is blank, then its 8-bit
    /// kind.
    const PORT_BYTES: usize = 4 + 1 + 4 + 1 + 1;

    /// The fewest bytes a parameter takes: its two texts as a port's, then its default, its
    /// minimum and its maximum in binary64, then its 8-bit kind, stepped or trigger, which
    /// has no field.
    const PARAM_BYTES: usize = 4 + 1 + 4 + 1 + 3 * 8 + 1;

    /// The keys a leaf or a branch of the standard library's B-tree holds at most, its
    /// `CAPACITY`: `2 * B - 1`, `B` being 6. Held to the library's layout by
    /// `lays_out_the_b_tree_and_grows_a_vector_as_the_bound_reads_them`.
    const CAPACITY: usize = 11;

    /// The keys a leaf or a branch of that B-tree holds at least, but its root: `B - 1`,
    /// what a split leaves on each side (`MIN_LEN_AFTER_SPLIT`), and the reader removes no
    /// key, so that a tree of `n` keys has at most `n / 5 + 1` leaves and branches.
    const MIN_KEYS: usize = 5;

    /// The reservations of a vector grown one push at a time add up to at most this many
    /// times the bytes of its items: its capacity doubles from 4 items (the standard
    /// library's smallest for items of 2 to 1,024 bytes), so they add up to `2C - 4` items for
    /// a capacity `C`, under 4 times the items when `C` exceeds 4 (it is then under twice the
    /// items), and to 4 items, at most 4 times the items, when it does not.
    const GROWTH: usize = 4;

    /// A leaf of the standard library's B-tree, laid out as its `LeafNode` (the same
    /// fields, of the same types, in a struct of the default representation), so that its
    /// size is the size the library reserves for one; never built.
    #[expect(dead_code, reason = "a layout measured by size_of, never built")]
    struct Leaf<K, V> {
        /// The branch above it.
        parent: Option<NonNull<()>>,
        /// Its place among its parent's edges.
        parent_idx: MaybeUninit<u16>,
        /// The keys it holds.
        len: u16,
        /// Its keys.
        keys: [MaybeUninit<K>; CAPACITY],
        /// Its values.
        vals: [MaybeUninit<V>; CAPACITY],
    }

    /// A branch of the standard library's B-tree, laid out as its `InternalNode`
    /// (`repr(C)`, a leaf then its edges, one more than its keys); never built.
    #[repr(C)]
    struct Internal<K, V> {
        /// What a leaf holds.
        data: Leaf<K, V>,
        /// Its children.
        edges: [MaybeUninit<NonNull<()>>; CAPACITY + 1],
    }

    /// The most bytes a leaf or a branch of a B-tree of keys `K` and values `V` takes: a
    /// branch's, larger than a leaf's.
    const fn branch<K, V>() -> usize {
        size_of::<Internal<K, V>>()
    }

    /// The most bytes the reader asks of the heap per item of a list of `T`, in fifths of a
    /// byte: its vector's growth, then its share of the B-tree of the names read so far
    /// (keyed by the name, its value the item's position): a leaf or a branch per
    /// [`MIN_KEYS`] names, each of a branch's bytes at most.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    const fn per_item_fifths<T>() -> usize {
        MIN_KEYS * GROWTH * size_of::<T>() + branch::<&str, u32>()
    }

    /// The factor of the bound: the most bytes per byte of a description any item asks of
    /// the heap, a port or a parameter, each taking its fewest bytes, rounded up to a whole
    /// number of bytes.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn factor() -> usize {
        [
            (per_item_fifths::<DescribedPort<'_>>(), PORT_BYTES),
            (per_item_fifths::<DescribedParam<'_>>(), PARAM_BYTES),
        ]
        .into_iter()
        .map(|(fifths, bytes)| fifths.div_ceil(MIN_KEYS * bytes))
        .max()
        .unwrap_or(0)
    }

    /// The fixed term of the bound: the branch of a B-tree each list of names (the inlets,
    /// the outlets, the parameters) may hold beyond one per [`MIN_KEYS`] names, and what the
    /// one capability a list keeps at most asks (a second repeats it, refused before it is
    /// kept): its vector's 8 items at most, the standard library's smallest capacity for
    /// items of a byte, and the one leaf of its B-tree, a branch's bytes at most.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    const fn fixed() -> usize {
        3 * branch::<&str, u32>() + 8 * size_of::<Capability>() + branch::<Capability, u32>()
    }

    /// The most bytes reading a description of `bytes` bytes asks of the heap: [`fixed`],
    /// plus [`factor`] times its bytes.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn bound(bytes: usize) -> usize {
        fixed() + factor() * bytes
    }

    /// Whether `reserved` bytes asked of the heap reading a description of `bytes` bytes are
    /// within [`bound`], or why not.
    fn within_bound(bytes: usize, reserved: usize) -> Result<(), String> {
        let most = bound(bytes);
        if reserved <= most {
            Ok(())
        } else {
            Err(format!(
                "{reserved} bytes reserved for a description of {bytes} bytes, more than {most}"
            ))
        }
    }

    /// `number` in decimal, its digits grouped by three with commas, as the specification
    /// writes its numbers.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn grouped(number: usize) -> String {
        let digits = number.to_string();
        let mut written = String::new();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                written.push(',');
            }
            written.push(digit);
        }
        written
    }

    /// The name of item `index` of a list, the shortest unused: a printable ASCII character
    /// other than a space for each of the first 94, then two, then three, the most a list of
    /// a description at its limit holds needing no more.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn name(index: usize) -> Vec<u8> {
        let digits = usize::from(b'~' - b'!') + 1;
        let (mut left, mut length, mut names) = (index, 1, digits);
        while left >= names {
            left -= names;
            length += 1;
            names *= digits;
        }
        let mut written = vec![b'!'; length];
        for byte in written.iter_mut().rev() {
            *byte = b'!' + u8::try_from(left % digits).unwrap_or(0);
            left /= digits;
        }
        written
    }

    /// `text` as a text of a description: its length, then its bytes.
    fn text(text: &[u8]) -> Vec<u8> {
        let mut written = u32::try_from(text.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes()
            .to_vec();
        written.extend(text);
        written
    }

    /// The largest description, built to ask the most of the heap: [`DESCRIPTION_BYTES_MAX`]
    /// bytes, [`PORTS_MAX`] inlets and as many outlets, then as many parameters as the
    /// bytes left hold, every item with its shortest unique name and a description text of
    /// one byte, and the one capability, the box type's description text taking the bytes
    /// left over. With the counts of its lists.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn largest() -> (Vec<u8>, [usize; 4]) {
        let limit = usize::try_from(DESCRIPTION_BYTES_MAX).unwrap_or(usize::MAX);
        let ports = usize::try_from(PORTS_MAX).unwrap_or(usize::MAX);
        let port = |index| [text(&name(index)), text(b"x"), vec![0]].concat();
        let param = |index| {
            let mut item = [text(&name(index)), text(b"x")].concat();
            for value in [0.0_f64, 0.0_f64, 1.0_f64] {
                item.extend(value.to_bits().to_le_bytes());
            }
            // Stepped, the kind of fewest bytes.
            item.push(1);
            item
        };
        let mut lists = vec![];
        for _ in 0..2_u8 {
            lists.extend(u32::try_from(ports).unwrap_or(0).to_le_bytes());
            for index in 0..ports {
                lists.extend(port(index));
            }
        }
        // The fields around the lists: the version, the mode, the response, the name, a
        // description text of a byte, the count of the parameters and the capability's list.
        let around = 4 + 1 + 1 + 5 + 5 + 4 + 5;
        let mut params = vec![];
        let mut count = 0;
        while around + lists.len() + params.len() + param(count).len() <= limit {
            params.extend(param(count));
            count += 1;
        }
        let left = limit - around - lists.len() - params.len();
        let mut bytes = vec![1, 0, 0, 0, 0, 0];
        bytes.extend(text(b"n"));
        bytes.extend(text(&vec![b'x'; 1 + left]));
        bytes.extend(lists);
        bytes.extend(u32::try_from(count).unwrap_or(0).to_le_bytes());
        bytes.extend(params);
        bytes.extend([1, 0, 0, 0, 0]);
        (bytes, [ports, ports, count, 1])
    }

    /// The counts of the lists of `description`.
    fn counts(description: &Description<'_>) -> [usize; 4] {
        [
            description.inlets().len(),
            description.outlets().len(),
            description.params().len(),
            description.capabilities().len(),
        ]
    }

    /// A reader making an honest mistake: it reserves the inlets `bytes` announce before it
    /// reads them (`Vec::with_capacity`, as a reader trusting the count would), then reads
    /// the description as [`Description::read`] does.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn reserving_the_count_announced(bytes: &[u8]) -> Option<Description<'_>> {
        let announced = bytes
            .get(START.len()..START.len() + 4)
            .and_then(|count| <[u8; 4]>::try_from(count).ok())
            .map_or(0, u32::from_le_bytes);
        let reserved: Vec<DescribedPort<'_>> =
            Vec::with_capacity(usize::try_from(announced).unwrap_or(0));
        drop(reserved);
        Description::read(bytes).ok()
    }

    #[test]
    fn lays_out_the_b_tree_and_grows_a_vector_as_the_bound_reads_them() {
        let names: Vec<String> = (0..12_u8).map(|index| format!("{index:02}")).collect();
        let tree = |keys: usize| {
            heap_reserved_during(|| {
                let mut names_read = BTreeMap::new();
                for (index, key) in names.iter().take(keys).enumerate() {
                    let _: Option<u32> =
                        names_read.insert(key.as_str(), u32::try_from(index).unwrap_or(0));
                }
                names_read
            })
            .map(|(_, reserved)| reserved)
            .expect("the counting allocator is installed")
        };
        let leaf = size_of::<Leaf<&str, u32>>();
        assert_eq!(
            [tree(1), tree(CAPACITY), tree(CAPACITY + 1)],
            [leaf, leaf, 2 * leaf + branch::<&str, u32>()],
            "a leaf, full, then split under a branch"
        );
        let (_, capability) = heap_reserved_during(|| {
            let mut capabilities = BTreeMap::new();
            let _: Option<u32> = capabilities.insert(Capability::AudioOutput, 0_u32);
            capabilities
        })
        .expect("the counting allocator is installed");
        assert_eq!(
            capability,
            size_of::<Leaf<Capability, u32>>(),
            "a capability's"
        );
        assert!(
            size_of::<Capability>() <= 1,
            "8 of them in the smallest vector"
        );
        for size in [
            size_of::<DescribedPort<'_>>(),
            size_of::<DescribedParam<'_>>(),
        ] {
            assert!((2..=1_024).contains(&size), "{size}: grown from 4 items");
        }
        // The growth, on items of a port's size: 4, then 8 items for a fifth, and never more
        // than GROWTH times the items pushed.
        let pushed = |items: usize| {
            heap_reserved_during(|| {
                let mut grown = vec![];
                for _ in 0..items {
                    grown.push([0_u8; 40]);
                }
                grown
            })
            .map(|(_, reserved)| reserved)
            .expect("the counting allocator is installed")
        };
        assert_eq!(
            [pushed(1), pushed(4), pushed(5)],
            [160, 160, 480],
            "4, then 8"
        );
        for items in 1..=1_000 {
            assert!(pushed(items) <= GROWTH * items * 40, "{items} items");
        }
    }

    #[test]
    fn asks_the_heap_for_at_most_the_stated_factor_of_the_bytes() {
        let (bytes, given) = largest();
        let limit = usize::try_from(DESCRIPTION_BYTES_MAX).unwrap_or(usize::MAX);
        assert_eq!(bytes.len(), limit, "the largest description");
        let (read, reserved) =
            heap_reserved_during(|| Description::read(&bytes).map(|read| counts(&read)))
                .expect("the counting allocator is installed");
        assert_eq!(read, Ok(given), "read whole");
        assert_eq!(within_bound(bytes.len(), reserved), Ok(()), "at the limit");

        // One byte more, refused before any of it is read, alone and through a header.
        let mut memory = [
            0_u32.to_le_bytes(),
            u32::try_from(limit + 1).unwrap_or(0).to_le_bytes(),
        ]
        .concat();
        memory.extend(&bytes);
        memory.push(0);
        let longer = memory.get(8..).unwrap_or_default();
        let too_long = Fault::TooLong {
            bytes: u64::try_from(limit + 1).unwrap_or(0),
        };
        let (refused, refusing) = heap_reserved_during(|| {
            [
                Description::read(longer).err(),
                Header::read(0, Window::whole(&memory))
                    .ok()
                    .and_then(|header| Description::read(header.description_bytes()).err()),
            ]
            .map(|error| error.map(|refused| (refused.field, refused.fault)))
        })
        .expect("the counting allocator is installed");
        assert_eq!(
            (refused, refusing),
            ([Some((Field::Whole, too_long)); 2], 0),
            "one byte more"
        );

        // The cheat: a reader reserving the inlets announced, refused by the same bound.
        let mut cut = START.to_vec();
        cut.extend(PORTS_MAX.to_le_bytes());
        let (_, honest) = heap_reserved_during(|| Description::read(&cut).is_ok())
            .expect("the counting allocator is installed");
        assert_eq!(within_bound(cut.len(), honest), Ok(()), "the honest reader");
        let (_, cheat) = heap_reserved_during(|| reserving_the_count_announced(&cut).is_some())
            .expect("the counting allocator is installed");
        assert_eq!(
            within_bound(cut.len(), cheat),
            Err(format!(
                "{cheat} bytes reserved for a description of {} bytes, more than {}",
                cut.len(),
                bound(cut.len())
            )),
            "the cheat"
        );

        // The specification states the factor and the fixed term as they are derived here,
        // on a host of 64-bit addresses.
        assert_eq!(size_of::<usize>(), 8, "the figures of 64-bit addresses");
        let stated = format!(
            "at most {} times its bytes plus {} bytes on a host of 64-bit addresses",
            factor(),
            grouped(fixed())
        );
        assert!(SPEC.contains(&stated), "the specification states: {stated}");
    }

    /// The fewest bytes every description takes beside its items: the algorithm version, the
    /// mode, the response, the name and the description text, each text of a byte at least,
    /// and the counts of its four lists.
    const FIELDS_BYTES: usize = 4 + 1 + 1 + 5 + 5 + 4 * 4;

    /// The smallest engine block a build offers.
    const SMALLEST: usize = ENGINE_BLOCKS[0];

    /// The largest engine block a build offers.
    const LARGEST: usize = ENGINE_BLOCKS[ENGINE_BLOCKS.len() - 1];

    /// The parameter of the box types measured, which they ignore.
    const LEVEL: ParamSpec = audio_core::param!("level", "Ignored", 0.0, 0.0, 1.0);

    /// A box type of the parameters given, which its box ignores, writing silence.
    macro_rules! still {
        ($name:ident, $count:literal) => {
            /// A box writing silence, whatever its parameters.
            #[derive(Debug)]
            struct $name;

            impl<S: Sample, const N: usize> Object<S, N> for $name {
                fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
                    for output in outputs {
                        output.fill(S::ZERO);
                    }
                }
            }

            impl<S: Sample, const N: usize> Driven<S, N, $count> for $name {
                fn set(&mut self, _values: Values<$count>) {}

                fn process_driven(
                    &mut self,
                    inputs: &[Block<S, N>],
                    outputs: &mut [Block<S, N>],
                    _driving: Driving<'_, N, $count>,
                ) {
                    Object::<S, N>::process(self, inputs, outputs);
                }
            }

            impl Create<$count> for $name {
                const BOX_MODE: BoxMode = BoxMode::LiveCapable;
                // A static the constant borrows: 256 specs are more bytes than a stack
                // array may hold, and a static is never on the stack.
                const PARAMS: &'static [ParamSpec; $count] = {
                    static ALL: [ParamSpec; $count] = [LEVEL; $count];
                    &ALL
                };

                fn create<S: Sample, const N: usize>(
                    _rate: SampleRate,
                    _values: Values<$count>,
                ) -> impl Driven<S, N, $count> + 'static {
                    Self
                }
            }
        };
    }

    still!(OneParam, 1);
    still!(ManyParams, 256);

    /// A box writing silence, of no parameter.
    #[derive(Debug)]
    struct Still;

    impl<S: Sample, const N: usize> Object<S, N> for Still {
        fn process(&mut self, _inputs: &[Block<S, N>], outputs: &mut [Block<S, N>]) {
            for output in outputs {
                output.fill(S::ZERO);
            }
        }
    }

    impl Create<0> for Still {
        const BOX_MODE: BoxMode = BoxMode::LiveCapable;
        const PARAMS: &'static [ParamSpec; 0] = &[];

        fn create<S: Sample, const N: usize>(
            _rate: SampleRate,
            _values: Values<0>,
        ) -> impl Driven<S, N, 0> + 'static {
            Self
        }
    }

    /// The box type `still~` of `T`'s `K` parameters, `inlets` inlets and `outlets` outlets,
    /// as one loaded at run time.
    fn still<T: Create<K>, const K: usize>(inlets: usize, outlets: usize) -> Spec {
        let ports = |count: usize| {
            (0..count)
                .map(|index| PortSpec {
                    name: Cow::Owned(format!("p{index}")),
                    description: Cow::Borrowed("A port"),
                    kind: audio_core::PortKind::Signal,
                })
                .collect()
        };
        Spec::new(ObjectSpec::loaded::<T, K>(
            String::from("still~"),
            String::from("Silence."),
            ports(inlets),
            ports(outlets),
            vec![],
            AlgorithmVersion::FIRST,
        ))
    }

    /// The bytes a plan of one box of `spec`, alone, keeps on the heap, at the engine block
    /// `N` in `S`.
    fn plan_bytes<S: Sample, const N: usize>(spec: &Spec) -> usize {
        let patch = Patch::new(
            vec![Node {
                id: NodeId(1),
                kind: String::from(spec.name()),
                params: BTreeMap::new(),
            }],
            vec![],
        )
        .expect("one box");
        let rate = SampleRate::new(48_000).expect("a rate");
        let (plan, kept) = heap_bytes_during(|| {
            Plan::<S, Box<dyn BoxInstance<S, N>>, N>::build(
                &patch,
                core::slice::from_ref(spec),
                rate,
                ExecutionMode::Live,
            )
            .ok()
        })
        .expect("the counting allocator is installed");
        assert!(plan.is_some(), "built");
        kept
    }

    /// The bytes a box of `params` parameters and `ports` ports, its inlets and its outlets
    /// together, holds on the host at an engine block of `frames` frames, a sample taking
    /// `sample` bytes, beside a few words per structure: per parameter its spec's
    /// [`ParamSpec`], its value ([`ParamValues`]) and the block driving it ([`DrivenValues`]),
    /// all in binary64, then a block per port, its inlet's or its outlet's bus slot.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    const fn on_host(params: usize, ports: usize, frames: usize, sample: usize) -> usize {
        params * (size_of::<ParamSpec>() + size_of::<Binary64>() + frames * size_of::<Binary64>())
            + ports * frames * sample
    }

    /// The bytes it holds in the module's memory: its parameter region, a binary64 per
    /// parameter, and a buffer per port, a span padded to [`BUFFER_ALIGNMENT`].
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn in_module(params: usize, ports: usize, frames: usize, sample: usize) -> usize {
        let alignment = usize::try_from(BUFFER_ALIGNMENT).unwrap_or(usize::MAX);
        params * size_of::<Binary64>() + ports * (frames * sample).next_multiple_of(alignment)
    }

    /// The most bytes `measure` gives a description of [`DESCRIPTION_BYTES_MAX`] bytes, of
    /// parameters and ports: its value at the corners of the counts, a linear function
    /// being largest at one of them, [`PORTS_MAX`] ports each way then the parameters the
    /// bytes left hold, or parameters alone.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn at_the_limit(measure: impl Fn(usize, usize) -> usize) -> usize {
        let budget = usize::try_from(DESCRIPTION_BYTES_MAX).unwrap_or(0) - FIELDS_BYTES;
        let ports = 2 * usize::try_from(PORTS_MAX).unwrap_or(0);
        measure((budget - ports * PORT_BYTES) / PARAM_BYTES, ports)
            .max(measure(budget / PARAM_BYTES, 0))
    }

    /// Checks that a plan gives a box a block per port in `S` at the engine block `N`, for
    /// `ports` inlets and as many outlets, and that a module's runs of as many take a stride
    /// per buffer.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn buffers<S: Sample, const N: usize>(ports: usize) {
        let sample = size_of::<S>();
        let given = plan_bytes::<S, N>(&still::<Still, 0>(ports, ports))
            - plan_bytes::<S, N>(&still::<Still, 0>(0, 0));
        assert_eq!(
            given,
            on_host(0, 2 * ports, N, sample),
            "{ports} ports each way at {N}"
        );
        let (frames, buffers) = (
            u32::try_from(N).unwrap_or(0),
            u32::try_from(ports).unwrap_or(0),
        );
        let ends = [
            BufferRun::<S>::new(Inputs::new(0), frames, buffers, u64::MAX).map(BufferRun::end),
            BufferRun::<S>::new(Outputs::new(0), frames, buffers, u64::MAX).map(BufferRun::end),
        ];
        let run = u64::try_from(in_module(0, ports, N, sample)).unwrap_or(0);
        assert_eq!(
            ends,
            [Ok(run); 2],
            "the runs of {ports} ports each way at {N}"
        );
    }

    /// Checks that `spec`'s values and the blocks driving them at the engine blocks hold what
    /// its `count` parameters take, and its spec a [`ParamSpec`] each.
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "counts and bytes of one description and one box, far from overflow"
    )]
    fn values(spec: &Spec, count: usize) {
        assert_eq!(
            size_of_val(spec.params()),
            count * size_of::<ParamSpec>(),
            "{count}"
        );
        let (_values, held) = heap_bytes_during(|| ParamValues::defaults(spec)).expect("counting");
        assert_eq!(held, count * size_of::<Binary64>(), "{count} values");
        let (_smallest, driving_smallest) =
            heap_bytes_during(|| DrivenValues::<SMALLEST>::within(spec, |_, _, _| 0.0_f64))
                .expect("counting");
        assert_eq!(
            driving_smallest,
            count * SMALLEST * size_of::<Binary64>(),
            "{count} at {SMALLEST}"
        );
        let (_largest, driving_largest) =
            heap_bytes_during(|| DrivenValues::<LARGEST>::within(spec, |_, _, _| 0.0_f64))
                .expect("counting");
        assert_eq!(
            driving_largest,
            count * LARGEST * size_of::<Binary64>(),
            "{count} at {LARGEST}"
        );
        assert_eq!(
            [refilled::<SMALLEST>(spec), refilled::<LARGEST>(spec)],
            [SMALLEST, LARGEST],
            "{count} refilled at both ends"
        );
        assert_eq!(
            on_host(count, 0, LARGEST, 0) - on_host(count, 0, SMALLEST, 0),
            count * (LARGEST - SMALLEST) * size_of::<Binary64>(),
            "the term of the blocks"
        );
    }

    /// Checks that the blocks driving `spec`'s parameters at the engine block `N`, once made,
    /// are refilled without a heap operation, then returns `N`. That a refill writes every
    /// value as a fresh one is audio-core's
    /// `refills_a_used_instance_as_a_fresh_one_is_made`.
    fn refilled<const N: usize>(spec: &Spec) -> usize {
        let mut driven = DrivenValues::<N>::within(spec, |_, _, _| 0.0_f64);
        let ((), operations) = heap_operations_during(|| {
            driven.refill(|_, _, frame| {
                if frame == N.saturating_sub(1) {
                    1.0_f64
                } else {
                    0.5_f64
                }
            });
        })
        .expect("counting");
        assert_eq!(operations, 0, "refilled at {N} without the heap");
        N
    }

    #[test]
    fn refills_the_driven_values_without_the_heap_at_every_engine_block() {
        let spec = still::<OneParam, 1>(0, 0);
        assert_eq!(
            [
                refilled::<1>(&spec),
                refilled::<16>(&spec),
                refilled::<32>(&spec),
                refilled::<64>(&spec),
                refilled::<128>(&spec),
                refilled::<256>(&spec),
                refilled::<441>(&spec),
                refilled::<512>(&spec),
                refilled::<1024>(&spec),
                refilled::<1_048_576>(&spec),
            ],
            ENGINE_BLOCK_SIZES,
            "every engine block of the matrix, the largest included"
        );
    }

    #[test]
    fn holds_what_its_description_counts() {
        assert_eq!(
            (ENGINE_BLOCKS.iter().min(), ENGINE_BLOCKS.iter().max()),
            (Some(&SMALLEST), Some(&LARGEST)),
            "the engine blocks at both ends"
        );
        // The fewest bytes: a description of one port and one parameter, each of the
        // shortest texts.
        let mut fewest = vec![1, 0, 0, 0, 0, 0];
        fewest.extend([text(b"n"), text(b"d")].concat());
        fewest.extend(1_u32.to_le_bytes());
        fewest.extend([text(b"a"), text(b"x"), vec![0]].concat());
        fewest.extend(0_u32.to_le_bytes());
        fewest.extend(1_u32.to_le_bytes());
        fewest.extend([text(b"a"), text(b"x")].concat());
        for value in [0.0_f64, 0.0_f64, 1.0_f64] {
            fewest.extend(value.to_bits().to_le_bytes());
        }
        fewest.push(2);
        fewest.extend(0_u32.to_le_bytes());
        assert_eq!(
            (
                fewest.len(),
                Description::read(&fewest).map(|read| counts(&read))
            ),
            (FIELDS_BYTES + PORT_BYTES + PARAM_BYTES, Ok([1, 0, 1, 0])),
            "the fewest bytes"
        );

        values(&still::<OneParam, 1>(0, 0), 1);
        values(&still::<ManyParams, 256>(0, 0), 256);
        let ports = usize::try_from(PORTS_MAX).unwrap_or(0);
        buffers::<Binary64, SMALLEST>(ports);
        buffers::<Binary32, SMALLEST>(ports);
        buffers::<Binary64, LARGEST>(1_024);
        buffers::<Binary32, LARGEST>(1_024);
        // The runs of the most ports at the largest block, which no plan here allocates.
        for sample in [size_of::<Binary64>(), size_of::<Binary32>()] {
            let frames = u32::try_from(LARGEST).unwrap_or(0);
            let end = if sample == size_of::<Binary64>() {
                BufferRun::<Binary64>::new(Inputs::new(0), frames, PORTS_MAX, u64::MAX)
                    .map(BufferRun::end)
            } else {
                BufferRun::<Binary32>::new(Inputs::new(0), frames, PORTS_MAX, u64::MAX)
                    .map(BufferRun::end)
            };
            let run = u64::try_from(in_module(0, ports, LARGEST, sample)).unwrap_or(0);
            assert_eq!(end, Ok(run), "{sample} bytes a sample");
        }

        // The specification states the formula and what it gives at the limit, at the
        // largest engine block in binary64, on a host of 64-bit addresses.
        assert_eq!(size_of::<usize>(), 8, "the figures of 64-bit addresses");
        let sample = size_of::<Binary64>();
        for stated in [
            format!(
                "P × ({} + {sample} + {sample} × N) + (I + O) × N × s bytes on the host",
                size_of::<ParamSpec>()
            ),
            format!(
                "s bytes a sample ({} in binary64, {} in binary32)",
                size_of::<Binary64>(),
                size_of::<Binary32>()
            ),
            format!("{sample} × P + (I + O) × the stride (section 2) in the module's memory"),
            format!(
                "at most {} bytes on the host and {} in the module's memory",
                grouped(at_the_limit(|params, given| on_host(
                    params, given, LARGEST, sample
                ))),
                grouped(at_the_limit(|params, given| in_module(
                    params, given, LARGEST, sample
                )))
            ),
            format!(
                "a port takes {PORT_BYTES} bytes at least and a parameter {PARAM_BYTES}, beside the {FIELDS_BYTES} of the fields every description holds"
            ),
        ] {
            assert!(SPEC.contains(&stated), "the specification states: {stated}");
        }
    }
}
