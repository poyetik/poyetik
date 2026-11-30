//! Tests of kernels chained on buffers that stay on the GPU: passes and copies in one
//! submission, buffers rewritten and read between submissions, dispatches over two
//! dimensions, what each buffer's values are made of, and every refusal before the GPU.

use super::{BufferId, Buffers, Effect, Kind, Step, foreign, kinds_after, proofs_after};
use crate::compare::{Mismatch, Place, Tolerance, Values};
use crate::layout::{Binding, Scalar};
use crate::run::tests::{gpu, kernel, own_gpu};
use crate::run::{Data, Kernel, Limits, RunError, Workgroups};
use crate::tier::Tier;

/// `mismatch`, as a check of the buffer `id` reports it.
fn inside(id: BufferId, mismatch: Mismatch) -> Mismatch {
    Mismatch::In {
        place: Place::Buffer(id),
        mismatch: Box::new(mismatch),
    }
}

/// Squares each input, one invocation per value.
const SQUARE: &str = "@group(0) @binding(0) var<storage, read> input: array<f32>;
@group(0) @binding(1) var<storage, read_write> squares: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&input) {
        squares[id.x] = input[id.x] * input[id.x];
    }
}
";

/// Adds a uniform offset to each square.
const OFFSET: &str = "@group(0) @binding(0) var<uniform> offset: vec4<f32>;
@group(0) @binding(1) var<storage, read> squares: array<f32>;
@group(0) @binding(2) var<storage, read_write> shifted: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&squares) {
        shifted[id.x] = squares[id.x] + offset.x;
    }
}
";

/// Writes `100 y + x` to each cell of a 16 by 4 grid, over workgroups of 8 by 8.
const GRID: &str = "@group(0) @binding(0) var<storage, read_write> cells: array<u32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < 16u && id.y < 4u {
        cells[id.y * 16u + id.x] = id.y * 100u + id.x;
    }
}
";

/// Reads two buffers of different scalars, and a structure of mixed members.
const READERS: &str = "struct Mixed { count: u32, scale: f32 }
@group(0) @binding(0) var<storage, read> words: array<u32>;
@group(0) @binding(1) var<storage, read> floats: array<f32>;
@group(0) @binding(2) var<storage, read_write> mixed: Mixed;

@compute @workgroup_size(1)
fn main() {
    mixed.count = words[0];
    mixed.scale = floats[0];
}
";

/// A uniform offset of `by`.
fn offset(by: f32) -> [f32; 4] {
    [by, 0.0, 0.0, 0.0]
}

#[test]
fn chains_passes_in_one_submission_and_copies_between_them() {
    let (square, shift) = (kernel(SQUARE), kernel(OFFSET));
    let mut buffers = Buffers::new(gpu());
    let input = buffers
        .add(Data::F32(&[1.0, 2.0, 3.0, -4.0]))
        .expect("a buffer");
    let squares = buffers.add(Data::Zeroed(16)).expect("a buffer");
    let by = buffers.add(Data::F32(&offset(0.5))).expect("a buffer");
    let shifted = buffers.add(Data::Zeroed(16)).expect("a buffer");
    let copied = buffers.add(Data::Zeroed(16)).expect("a buffer");
    let first = buffers
        .bind(&square, &[(0, 0, input), (0, 1, squares)])
        .expect("bound");
    let second = buffers
        .bind(&shift, &[(0, 1, squares), (0, 0, by), (0, 2, shifted)])
        .expect("bound, in any order");
    buffers
        .dispatch(&[
            Step::Pass(&first, Workgroups(1, 1, 1)),
            Step::Pass(&second, Workgroups(1, 1, 1)),
            Step::Copy {
                from: shifted,
                to: copied,
            },
        ])
        .expect("one submission");
    let exact = Tolerance::Exact;
    assert_eq!(
        buffers.check(squares, Values::F32(&[1.0, 4.0, 9.0, 16.0]), &exact, None),
        Ok(()),
        "the first pass's output, read between steps"
    );
    assert_eq!(
        buffers.check(shifted, Values::F32(&[1.5, 4.5, 9.5, 16.5]), &exact, None),
        Ok(()),
        "the second pass read the first's output on the GPU"
    );
    assert_eq!(
        buffers.check(copied, Values::F32(&[1.5, 4.5, 9.5, 16.5]), &exact, None),
        Ok(()),
        "copied after both passes, in the same submission"
    );
    assert_eq!(
        buffers.check(input, Values::F32(&[1.0, 2.0, 3.0, -4.0]), &exact, None),
        Ok(()),
        "an input, unchanged"
    );
}

#[test]
fn rewrites_buffers_between_submissions() {
    let (square, shift) = (kernel(SQUARE), kernel(OFFSET));
    let mut buffers = Buffers::new(gpu());
    let input = buffers.add(Data::F32(&[3.0, 5.0])).expect("a buffer");
    let squares = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let by = buffers.add(Data::F32(&offset(1.0))).expect("a buffer");
    let shifted = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let first = buffers
        .bind(&square, &[(0, 0, input), (0, 1, squares)])
        .expect("bound");
    let second = buffers
        .bind(&shift, &[(0, 0, by), (0, 1, squares), (0, 2, shifted)])
        .expect("bound");
    let both = [
        Step::Pass(&first, Workgroups(1, 1, 1)),
        Step::Pass(&second, Workgroups(1, 1, 1)),
    ];
    buffers.dispatch(&both).expect("a submission");
    let exact = Tolerance::Exact;
    assert_eq!(
        buffers.check(shifted, Values::F32(&[10.0, 26.0]), &exact, None),
        Ok(()),
        "the first submission"
    );
    buffers
        .write(by, Data::F32(&offset(-2.0)))
        .expect("a new offset");
    buffers
        .dispatch(&[Step::Pass(&second, Workgroups(1, 1, 1))])
        .expect("the second pass alone");
    assert_eq!(
        buffers.check(shifted, Values::F32(&[7.0, 23.0]), &exact, None),
        Ok(()),
        "the new offset, the squares kept on the GPU"
    );
    buffers
        .write(
            input,
            Data::Bytes(&7.0_f32.to_bits().to_le_bytes().repeat(2)),
        )
        .expect("new inputs, as bytes");
    buffers.write(shifted, Data::Zeroed(8)).expect("cleared");
    assert_eq!(
        buffers.bytes(shifted),
        Ok(vec![0; 8]),
        "zeros written over the whole buffer"
    );
    buffers.dispatch(&both).expect("both passes again");
    assert_eq!(
        buffers.check(shifted, Values::F32(&[47.0, 47.0]), &exact, None),
        Ok(()),
        "the new inputs through both passes"
    );
}

#[test]
fn dispatches_over_two_dimensions() {
    let grid = kernel(GRID);
    let mut buffers = Buffers::new(gpu());
    let cells = buffers.add(Data::Zeroed(256)).expect("a buffer");
    let bound = buffers.bind(&grid, &[(0, 0, cells)]).expect("bound");
    buffers
        .dispatch(&[Step::Pass(&bound, Workgroups(2, 1, 1))])
        .expect("16 by 8 invocations");
    let mut expected = [0_u32; 64];
    for (index, cell) in (0_u32..).zip(expected.iter_mut()) {
        let (row, column) = (index / 16, index % 16);
        *cell = row * 100 + column;
    }
    assert_eq!(
        buffers.check(cells, Values::U32(&expected), &Tolerance::Exact, None),
        Ok(()),
        "each cell of the 16 by 4 grid written by its invocation"
    );
}

#[test]
fn binds_a_kernel_that_binds_nothing() {
    let empty = kernel("@compute @workgroup_size(1)\nfn main() {}\n");
    let mut buffers = Buffers::new(gpu());
    let kept = buffers.add(Data::U32(&[9])).expect("a buffer");
    let bound = buffers.bind(&empty, &[]).expect("bound to nothing");
    buffers
        .dispatch(&[Step::Pass(&bound, Workgroups(1, 1, 1))])
        .expect("a pass");
    assert_eq!(
        buffers.check(kept, Values::U32(&[9]), &Tolerance::Exact, None),
        Ok(()),
        "a buffer it does not bind, untouched"
    );
}

#[test]
fn reads_a_buffer_as_what_was_last_put_in_it() {
    let readers = kernel(READERS);
    let mut buffers = Buffers::new(gpu());
    let words = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let floats = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let mixed = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let exact = Tolerance::Exact;
    let bound = buffers
        .bind(&readers, &[(0, 0, words), (0, 1, floats), (0, 2, mixed)])
        .expect("bound");
    buffers
        .dispatch(&[Step::Pass(&bound, Workgroups(1, 1, 1))])
        .expect("a pass");
    assert_eq!(
        buffers.check(words, Values::F32(&[0.0]), &exact, None),
        Ok(()),
        "only read by the kernel: still read as the reference's kind"
    );
    assert_eq!(
        buffers.check(mixed, Values::U32(&[0, 0]), &exact, None),
        Err(inside(
            mixed,
            Mismatch::Kinds {
                actual: "mixed or padded",
                expected: "u32"
            }
        )),
        "written through mixed members"
    );
    assert_eq!(
        buffers.check(mixed, Values::Bytes(&[0; 8]), &exact, None),
        Ok(()),
        "mixed members as bytes"
    );
    assert_eq!(
        buffers.write(mixed, Data::U32(&[1, 2])),
        Ok(()),
        "values written over mixed members, which they replace"
    );
    assert_eq!(
        buffers.check(mixed, Values::U32(&[1, 2]), &exact, None),
        Ok(()),
        "now the u32 values written"
    );
    assert_eq!(
        buffers.write(floats, Data::U32(&[1])),
        Ok(()),
        "u32 values over zeros"
    );
    assert_eq!(
        buffers.check(floats, Values::F32(&[0.0]), &exact, None),
        Err(inside(
            floats,
            Mismatch::Kinds {
                actual: "u32",
                expected: "f32"
            }
        )),
        "read as the values written"
    );
    assert_eq!(
        buffers.write(floats, Data::Bytes(&[0, 0, 0xc0, 0x3f])),
        Ok(()),
        "bytes over values"
    );
    assert_eq!(
        buffers.check(floats, Values::F32(&[1.5]), &exact, None),
        Ok(()),
        "bytes are read as the reference's kind"
    );
    let typed = buffers.add(Data::I32(&[-1_i32])).expect("a buffer");
    assert_eq!(
        buffers.check(typed, Values::U32(&[u32::MAX]), &exact, None),
        Err(inside(
            typed,
            Mismatch::Kinds {
                actual: "i32",
                expected: "u32"
            }
        )),
        "added as i32"
    );
}

/// Writes one word as `u32`, and one as `f32`, over the same binding.
const WRITERS: [&str; 2] = [
    "@group(0) @binding(0) var<storage, read_write> word: array<u32>;
@compute @workgroup_size(1)
fn main() { word[0] = 0x3fc00000u; }
",
    "@group(0) @binding(0) var<storage, read_write> word: array<f32>;
@compute @workgroup_size(1)
fn main() { word[0] = 1.5; }
",
];

#[test]
fn refuses_at_the_dispatch_a_buffer_rewritten_with_another_scalar_since_it_was_bound() {
    let readers = kernel(READERS);
    let mut buffers = Buffers::new(gpu());
    let words = buffers.add(Data::U32(&[1])).expect("a buffer");
    let floats = buffers.add(Data::F32(&[1.5])).expect("a buffer");
    let mixed = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let bound = buffers
        .bind(&readers, &[(0, 0, words), (0, 1, floats), (0, 2, mixed)])
        .expect("bound");
    let pass = [Step::Pass(&bound, Workgroups(1, 1, 1))];
    buffers
        .write(floats, Data::U32(&[7]))
        .expect("a buffer takes values of any scalar");
    assert_eq!(
        buffers.dispatch(&pass),
        Err(RunError::BadLayout {
            group: 0,
            binding: 1,
            why: "u32 values given, the shader declares f32".to_owned()
        }),
        "u32 values the kernel would read as f32"
    );
    assert_eq!(buffers.bytes(mixed), Ok(vec![0; 8]), "nothing dispatched");
    buffers
        .write(floats, Data::F32(&[2.5]))
        .expect("the declared scalar again");
    assert_eq!(
        buffers.dispatch(&pass),
        Ok(()),
        "values of the scalar declared"
    );
}

#[test]
fn a_binding_alone_changes_nothing_of_what_a_buffer_holds() {
    let readers = kernel(READERS);
    let mut buffers = Buffers::new(gpu());
    let words = buffers.add(Data::U32(&[1])).expect("a buffer");
    let floats = buffers.add(Data::F32(&[1.5])).expect("a buffer");
    let mixed = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let bound = buffers
        .bind(&readers, &[(0, 0, words), (0, 1, floats), (0, 2, mixed)])
        .expect("bound");
    let exact = Tolerance::Exact;
    assert_eq!(
        buffers.check(mixed, Values::U32(&[0, 0]), &exact, None),
        Ok(()),
        "no pass has run: still the zeros it was added with"
    );
    buffers
        .dispatch(&[Step::Pass(&bound, Workgroups(1, 1, 1))])
        .expect("a pass");
    assert_eq!(
        buffers.check(mixed, Values::U32(&[1, 0x3fc0_0000]), &exact, None),
        Err(inside(
            mixed,
            Mismatch::Kinds {
                actual: "mixed or padded",
                expected: "u32"
            }
        )),
        "written through mixed members, once the pass has run"
    );
}

#[test]
fn a_buffer_holds_what_the_last_pass_wrote_whatever_the_order_of_the_bindings() {
    let kernels = WRITERS.map(kernel);
    // What each writer writes, and each reference is, as a mismatch names it.
    let kinds = ["u32", "f32"];
    let references = [Values::U32(&[0x3fc0_0000]), Values::F32(&[1.5])];
    for bound_first in [0_usize, 1] {
        for last in [0_usize, 1] {
            let mut buffers = Buffers::new(gpu());
            let word = buffers.add(Data::Zeroed(4)).expect("a buffer");
            let mut bound = [None, None];
            for which in [bound_first, 1 - bound_first] {
                let made = buffers
                    .bind(&kernels[which], &[(0, 0, word)])
                    .expect("bound");
                bound[which] = Some(made);
            }
            let pass = |which: usize| {
                Step::Pass(
                    bound[which].as_ref().expect("both bound"),
                    Workgroups(1, 1, 1),
                )
            };
            buffers
                .dispatch(&[pass(1 - last), pass(last)])
                .expect("two passes");
            assert_eq!(
                buffers.check(word, references[last], &Tolerance::Exact, None),
                Ok(()),
                "bound first: {bound_first}, run last: {last}"
            );
            assert_eq!(
                buffers.check(word, references[1 - last], &Tolerance::Exact, None),
                Err(inside(
                    word,
                    Mismatch::Kinds {
                        actual: kinds[last],
                        expected: kinds[1 - last]
                    }
                )),
                "not what the first pass wrote (bound first: {bound_first}, run last: {last})"
            );
        }
    }
}

#[test]
fn a_pass_after_a_write_leaves_what_the_pass_wrote() {
    let writer = kernel(WRITERS[0]);
    let mut buffers = Buffers::new(gpu());
    let word = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let floats = buffers.add(Data::F32(&[9.0])).expect("a buffer");
    let bound = buffers.bind(&writer, &[(0, 0, word)]).expect("bound");
    let pass = Step::Pass(&bound, Workgroups(1, 1, 1));
    let as_f32 = |set: &Buffers<'_>| set.check(word, Values::F32(&[1.5]), &Tolerance::Exact, None);
    let refused = Err(inside(
        word,
        Mismatch::Kinds {
            actual: "u32",
            expected: "f32",
        },
    ));
    buffers.dispatch(&[pass]).expect("a pass");
    buffers.write(word, Data::Zeroed(4)).expect("cleared");
    buffers.dispatch(&[pass]).expect("the pass again");
    assert_eq!(as_f32(&buffers), refused, "cleared, then written as u32");
    buffers
        .dispatch(&[
            Step::Copy {
                from: floats,
                to: word,
            },
            Step::Copy {
                from: word,
                to: floats,
            },
        ])
        .expect("copies");
    assert_eq!(
        buffers.dispatch(&[pass]),
        Err(RunError::BadLayout {
            group: 0,
            binding: 0,
            why: "f32 values given, the shader declares u32".to_owned()
        }),
        "the f32 values a copy brought, bound as u32"
    );
    buffers.write(word, Data::Zeroed(4)).expect("cleared");
    let zeros = buffers.add(Data::Zeroed(4)).expect("a buffer");
    buffers
        .dispatch(&[
            Step::Copy {
                from: zeros,
                to: word,
            },
            pass,
        ])
        .expect("a copy then a pass");
    assert_eq!(
        as_f32(&buffers),
        refused,
        "written as u32 after the copy, in one submission"
    );
}

#[test]
fn the_last_copy_onto_a_buffer_says_what_it_holds() {
    let mut buffers = Buffers::new(gpu());
    let words = buffers.add(Data::U32(&[7])).expect("a buffer");
    let floats = buffers.add(Data::F32(&[1.5])).expect("a buffer");
    let middle = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let last = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let copy = |from, to| Step::Copy { from, to };
    buffers
        .dispatch(&[
            copy(words, middle),
            copy(floats, middle),
            copy(middle, last),
        ])
        .expect("three copies");
    for held in [middle, last] {
        assert_eq!(
            buffers.check(held, Values::F32(&[1.5]), &Tolerance::Exact, None),
            Ok(()),
            "the f32 values of the second copy"
        );
        assert_eq!(
            buffers.check(held, Values::U32(&[0x3fc0_0000]), &Tolerance::Exact, None),
            Err(inside(
                held,
                Mismatch::Kinds {
                    actual: "f32",
                    expected: "u32"
                }
            )),
            "not the u32 values of the first"
        );
    }
}

/// The only binding of a kernel that binds one buffer declared `declared`.
fn only_binding(declared: &str) -> Binding {
    let used = if declared.ends_with("Mixed") {
        ".count"
    } else {
        "[0]"
    };
    let source = format!(
        "struct Mixed {{ count: u32, scale: f32 }}
@group(2) @binding(3) var<storage, {declared};
@compute @workgroup_size(1)
fn main() {{ _ = held{used}; }}
"
    );
    crate::tests::only_binding(&source)
}

#[test]
fn every_sequence_of_three_steps_leaves_the_kinds_of_a_hand_made_model() {
    /// The kinds a buffer may hold.
    const KINDS: [Kind; 6] = [
        Kind::Unknown,
        Kind::Given(Scalar::U32),
        Kind::Given(Scalar::F32),
        Kind::Written(Scalar::U32),
        Kind::Written(Scalar::F32),
        Kind::Mixed,
    ];
    /// The bindings of the passes.
    const DECLARED: [&str; 6] = [
        "read> held: array<u32>",
        "read> held: array<f32>",
        "read> held: Mixed",
        "read_write> held: array<u32>",
        "read_write> held: array<f32>",
        "read_write> held: Mixed",
    ];
    /// What each kind (a row, in the order of `KINDS`) becomes after a pass over each binding
    /// (a column, in the order of `DECLARED`), by its place in `KINDS`; none where the pass
    /// is refused.
    const AFTER: [[Option<usize>; 6]; 6] = [
        [Some(0), Some(0), Some(0), Some(3), Some(4), Some(5)],
        [Some(1), None, None, Some(3), None, None],
        [None, Some(2), None, None, Some(4), None],
        [Some(3), Some(3), Some(3), Some(3), Some(4), Some(5)],
        [Some(4), Some(4), Some(4), Some(3), Some(4), Some(5)],
        [Some(5), Some(5), Some(5), Some(3), Some(4), Some(5)],
    ];
    /// Every step over two buffers: each pass over each buffer, then both copies.
    const STEPS: usize = 14;
    let slots: Vec<[(Binding, usize); 1]> = (0..12_usize)
        .map(|step| [(only_binding(DECLARED[step % 6]), step / 6)])
        .collect();
    let mut refused = 0_u32;
    let mut accepted = 0_u32;
    for start in 0..36_usize {
        for sequence in 0..STEPS * STEPS * STEPS {
            let steps = [
                sequence % STEPS,
                sequence / STEPS % STEPS,
                sequence / STEPS / STEPS,
            ];
            for length in 0..=3_usize {
                let mut model = Some([start % 6, start / 6]);
                for step in &steps[..length] {
                    model = model.and_then(|[first, second]| match step {
                        12 => Some([first, first]),
                        13 => Some([second, second]),
                        0..=5 => AFTER[first][*step].map(|after| [after, second]),
                        _ => AFTER[second][step - 6].map(|after| [first, after]),
                    });
                }
                let effects: Vec<Effect<'_>> = steps[..length]
                    .iter()
                    .map(|step| match step {
                        12 => Effect::Copy { from: 0, to: 1 },
                        13 => Effect::Copy { from: 1, to: 0 },
                        pass => Effect::Pass(&slots[*pass], None),
                    })
                    .collect();
                let held = vec![KINDS[start % 6], KINDS[start / 6]];
                let found = kinds_after(held, &effects);
                if let Some([first, second]) = model {
                    accepted += 1;
                    assert_eq!(
                        found,
                        Ok(vec![KINDS[first], KINDS[second]]),
                        "start {start}, steps {:?}",
                        &steps[..length]
                    );
                } else {
                    refused += 1;
                    assert!(
                        matches!(
                            found,
                            Err(RunError::BadLayout {
                                group: 2,
                                binding: 3,
                                ..
                            })
                        ),
                        "start {start}, steps {:?}: {found:?}",
                        &steps[..length]
                    );
                }
            }
        }
    }
    assert!(
        refused > 10_000 && accepted > 10_000,
        "both sides reached: {refused} refused, {accepted} accepted"
    );
}

#[test]
fn refuses_a_place_that_is_none_of_the_set_s() {
    let slot = [(only_binding("read> held: array<u32>"), 1_usize)];
    for effect in [
        Effect::Pass(&slot, None),
        Effect::Copy { from: 1, to: 0 },
        Effect::Copy { from: 0, to: 1 },
    ] {
        assert_eq!(
            kinds_after(vec![Kind::Unknown], &[effect]),
            Err(foreign()),
            "{effect:?}"
        );
    }
}

#[test]
fn lets_a_pass_read_what_another_wrote_as_another_scalar() {
    let writer = kernel(
        "@group(0) @binding(0) var<storage, read_write> bits: array<u32>;
@compute @workgroup_size(1)
fn main() { bits[0] = 0x3fc00000u; }
",
    );
    let reader = kernel(
        "@group(0) @binding(0) var<storage, read> floats: array<f32>;
@group(0) @binding(1) var<storage, read_write> doubled: array<f32>;
@compute @workgroup_size(1)
fn main() { doubled[0] = floats[0] * 2.0; }
",
    );
    let mut buffers = Buffers::new(gpu());
    let shared = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let doubled = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let copied = buffers.add(Data::F32(&[9.0])).expect("a buffer");
    let first = buffers.bind(&writer, &[(0, 0, shared)]).expect("bound");
    let second = buffers
        .bind(&reader, &[(0, 0, shared), (0, 1, doubled)])
        .expect("the u32 a kernel wrote, bound as f32, as WebGPU allows");
    buffers
        .dispatch(&[
            Step::Pass(&first, Workgroups(1, 1, 1)),
            Step::Pass(&second, Workgroups(1, 1, 1)),
            Step::Copy {
                from: shared,
                to: copied,
            },
        ])
        .expect("a submission");
    let exact = Tolerance::Exact;
    assert_eq!(
        buffers.check(doubled, Values::F32(&[3.0]), &exact, None),
        Ok(()),
        "1.5, written as its bits, doubled"
    );
    assert_eq!(
        buffers.check(shared, Values::U32(&[0x3fc0_0000]), &exact, None),
        Ok(()),
        "read back as the u32 its writer declares"
    );
    assert_eq!(
        buffers.check(copied, Values::U32(&[0x3fc0_0000]), &exact, None),
        Ok(()),
        "a copy holds what its source held, not the f32 first given"
    );
    let given = buffers.add(Data::U32(&[1])).expect("a buffer");
    assert_eq!(
        buffers
            .bind(&reader, &[(0, 0, given), (0, 1, doubled)])
            .map(drop),
        Err(RunError::BadLayout {
            group: 0,
            binding: 0,
            why: "u32 values given, the shader declares f32".to_owned()
        }),
        "values the test gave are still checked against each binding"
    );
}

#[test]
fn makes_writes_copies_and_reads_a_buffer_of_no_byte() {
    let mut buffers = Buffers::new(gpu());
    let exact = Tolerance::Exact;
    let empty = buffers.add(Data::Zeroed(0)).expect("a buffer");
    let values = buffers.add(Data::F32(&[])).expect("a buffer");
    assert_eq!(buffers.write(empty, Data::U32(&[])), Ok(()), "written");
    buffers
        .dispatch(&[Step::Copy {
            from: values,
            to: empty,
        }])
        .expect("copied");
    for id in [empty, values] {
        assert_eq!(buffers.bytes(id), Ok(Vec::new()), "read");
        assert_eq!(
            buffers.check(id, Values::F32(&[]), &exact, None),
            Ok(()),
            "checked"
        );
        assert_eq!(
            buffers.check(id, Values::F32(&[0.0]), &exact, None),
            Err(inside(
                id,
                Mismatch::Lengths {
                    actual: 0,
                    expected: 1
                }
            )),
            "no value to compare with one"
        );
    }
}

#[test]
fn copies_carry_what_each_buffer_held_in_their_order() {
    let mut buffers = Buffers::new(gpu());
    let words = buffers.add(Data::U32(&[7])).expect("a buffer");
    let middle = buffers.add(Data::F32(&[0.0])).expect("a buffer");
    let last = buffers.add(Data::I32(&[0_i32])).expect("a buffer");
    buffers
        .dispatch(&[
            Step::Copy {
                from: words,
                to: middle,
            },
            Step::Copy {
                from: middle,
                to: last,
            },
        ])
        .expect("two copies");
    assert_eq!(
        buffers.check(last, Values::U32(&[7]), &Tolerance::Exact, None),
        Ok(()),
        "the u32 values, through the buffer copied in the same submission"
    );
}

#[test]
fn reads_a_buffer_of_no_kind_yet_as_the_reference_s_until_values_are_written() {
    let mut buffers = Buffers::new(gpu());
    let never = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let exact = Tolerance::Exact;
    for expected in [
        Values::U32(&[0]),
        Values::I32(&[0_i32]),
        Values::F32(&[0.0]),
        Values::Bytes(&[0, 0, 0, 0]),
    ] {
        assert_eq!(
            buffers.check(never, expected, &exact, None),
            Ok(()),
            "zeros never bound, read as the reference's kind: {expected:?}"
        );
    }
    assert_eq!(
        buffers.write(never, Data::I32(&[-3_i32])),
        Ok(()),
        "values into a buffer of no kind yet"
    );
    assert_eq!(
        buffers.check(never, Values::I32(&[-3_i32]), &exact, None),
        Ok(()),
        "now i32"
    );
    assert_eq!(
        buffers.check(never, Values::F32(&[0.0]), &exact, None),
        Err(inside(
            never,
            Mismatch::Kinds {
                actual: "i32",
                expected: "f32"
            }
        )),
        "no longer read as another kind"
    );
}

#[test]
fn refuses_a_binding_that_does_not_fit_before_the_gpu() {
    let (square, shift, readers) = (kernel(SQUARE), kernel(OFFSET), kernel(READERS));
    let mut buffers = Buffers::new(gpu());
    let input = buffers.add(Data::F32(&[1.0])).expect("a buffer");
    let words = buffers.add(Data::U32(&[1])).expect("a buffer");
    let out = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let odd = buffers.add(Data::Zeroed(12)).expect("a buffer");
    let large = buffers.add(Data::Zeroed(65_552)).expect("a buffer");
    let bad = |group: u32, binding: u32, why: &str| {
        Err::<(), _>(RunError::BadLayout {
            group,
            binding,
            why: why.to_owned(),
        })
    };
    let cases = [
        (
            buffers
                .bind(&square, &[(0, 0, input), (0, 1, out), (1, 0, out)])
                .map(drop),
            bad(1, 0, "the shader binds no buffer there"),
        ),
        (
            buffers.bind(&square, &[(0, 0, input)]).map(drop),
            bad(0, 1, "no buffer given for it"),
        ),
        (
            buffers
                .bind(&square, &[(0, 0, input), (0, 1, out), (0, 1, odd)])
                .map(drop),
            bad(0, 1, "given more than once"),
        ),
        (
            buffers
                .bind(&square, &[(0, 0, words), (0, 1, out)])
                .map(drop),
            bad(0, 0, "u32 values given, the shader declares f32"),
        ),
        (
            buffers
                .bind(&shift, &[(0, 0, odd), (0, 1, input), (0, 2, out)])
                .map(drop),
            bad(0, 0, "12 bytes given, 16 expected"),
        ),
        (
            buffers
                .bind(&square, &[(0, 0, input), (0, 1, input)])
                .map(drop),
            bad(
                0,
                1,
                "its buffer is also bound at group 0 binding 0, and the kernel writes one of them",
            ),
        ),
        (
            buffers
                .bind(&readers, &[(0, 0, words), (0, 1, words), (0, 2, odd)])
                .map(drop),
            bad(0, 1, "u32 values given, the shader declares f32"),
        ),
    ];
    for (found, expected) in cases {
        assert_eq!(found, expected, "{expected:?}");
    }
    let writer_first = kernel(
        "@group(0) @binding(0) var<storage, read_write> written: array<u32>;
@group(0) @binding(1) var<storage, read> source: array<u32>;
@compute @workgroup_size(1)
fn main() { written[0] = source[0]; }
",
    );
    assert_eq!(
        buffers
            .bind(&writer_first, &[(0, 0, words), (0, 1, words)])
            .map(drop),
        bad(
            0,
            1,
            "its buffer is also bound at group 0 binding 0, and the kernel writes one of them",
        ),
        "written at the first binding, read at the second"
    );
    let wide = kernel(
        "@group(0) @binding(0) var<uniform> wide: array<vec4<u32>, 4097>;
@group(0) @binding(1) var<storage, read_write> first: array<u32>;
@compute @workgroup_size(1)
fn main() { first[0] = wide[4096].x; }
",
    );
    assert_eq!(
        buffers.bind(&wide, &[(0, 0, large), (0, 1, out)]).map(drop),
        Err(RunError::TooLarge {
            adapter: gpu().adapter().to_owned(),
            group: 0,
            binding: 0,
            bytes: 65_552,
            limit: 65_536
        }),
        "a uniform beyond WebGPU's 64 KiB"
    );
}

#[test]
fn binds_one_buffer_twice_where_the_kernel_only_reads_it() {
    let mut buffers = Buffers::new(gpu());
    let twice = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let both = kernel(
        "@group(0) @binding(0) var<storage, read> first: array<u32>;
@group(0) @binding(1) var<storage, read> second: array<u32>;
@group(0) @binding(2) var<storage, read_write> sum: array<u32>;
@compute @workgroup_size(1)
fn main() { sum[0] = first[0] + second[1]; }
",
    );
    let sum = buffers.add(Data::Zeroed(4)).expect("a buffer");
    buffers
        .write(twice, Data::U32(&[20, 22]))
        .expect("two words");
    let bound = buffers
        .bind(&both, &[(0, 0, twice), (0, 1, twice), (0, 2, sum)])
        .expect("one buffer read twice");
    buffers
        .dispatch(&[Step::Pass(&bound, Workgroups(1, 1, 1))])
        .expect("a pass");
    assert_eq!(
        buffers.check(sum, Values::U32(&[42]), &Tolerance::Exact, None),
        Ok(()),
        "read through both bindings"
    );
}

#[test]
fn refuses_buffers_bindings_and_kernels_of_another_set_or_device() {
    let square = kernel(SQUARE);
    let mut buffers = Buffers::new(gpu());
    let mut others = Buffers::new(gpu());
    let mine = buffers.add(Data::F32(&[2.0])).expect("a buffer");
    let out = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let theirs = others.add(Data::F32(&[2.0])).expect("a buffer");
    let their_out = others.add(Data::Zeroed(4)).expect("a buffer");
    let foreign = RunError::BadBuffer("a buffer of another set of buffers".to_owned());
    assert_eq!(
        buffers
            .bind(&square, &[(0, 0, theirs), (0, 1, out)])
            .map(drop),
        Err(foreign.clone()),
        "bound"
    );
    assert_eq!(
        buffers.write(theirs, Data::F32(&[1.0])),
        Err(foreign.clone()),
        "written"
    );
    assert_eq!(buffers.bytes(theirs), Err(foreign.clone()), "read");
    assert_eq!(
        buffers.check(theirs, Values::F32(&[2.0]), &Tolerance::Exact, None),
        Err(Mismatch::Unread(foreign.clone())),
        "checked"
    );
    for (from, to) in [(theirs, out), (mine, their_out)] {
        assert_eq!(
            buffers.dispatch(&[Step::Copy { from, to }]),
            Err(foreign.clone()),
            "copied"
        );
    }
    let their_pass = others
        .bind(&square, &[(0, 0, theirs), (0, 1, their_out)])
        .expect("bound to their buffers");
    assert_eq!(
        buffers.dispatch(&[Step::Pass(&their_pass, Workgroups(1, 1, 1))]),
        Err(RunError::BadBuffer(
            "a kernel bound to other buffers".to_owned()
        )),
        "a pass of another set"
    );
    let own = own_gpu(Limits::WebGpu);
    let elsewhere = Kernel::new(&own, SQUARE, "main").expect("a kernel");
    assert_eq!(
        buffers
            .bind(&elsewhere, &[(0, 0, mine), (0, 1, out)])
            .map(drop),
        Err(RunError::BadBuffer(
            "a kernel of another device than the buffers'".to_owned()
        )),
        "a kernel of another device"
    );
}

#[test]
fn refuses_buffers_and_steps_that_do_not_fit() {
    let square = kernel(SQUARE);
    let mut buffers = Buffers::new(gpu());
    assert_eq!(
        gpu().limits().max_buffer_size,
        268_435_456,
        "WebGPU's default largest buffer"
    );
    assert_eq!(
        buffers.add(Data::Bytes(&[1, 2, 3])),
        Err(RunError::BadBuffer(
            "3 bytes: a buffer holds whole 4-byte words".to_owned()
        )),
        "a part of a word"
    );
    assert_eq!(
        buffers.add(Data::Zeroed(268_435_460)),
        Err(RunError::BufferTooLarge {
            adapter: gpu().adapter().to_owned(),
            bytes: 268_435_460,
            limit: 268_435_456
        }),
        "one word past the largest buffer"
    );
    let largest = Buffers::new(gpu()).add(Data::Zeroed(268_435_456)).map(drop);
    assert_eq!(largest, Ok(()), "the largest buffer itself");
    let input = buffers.add(Data::F32(&[1.0, 2.0])).expect("a buffer");
    let out = buffers.add(Data::Zeroed(8)).expect("a buffer");
    let short = buffers.add(Data::Zeroed(4)).expect("a buffer");
    assert_eq!(
        buffers.write(input, Data::F32(&[1.0])),
        Err(RunError::BadBuffer(
            "4 bytes written to buffer 0 of its set, of 8".to_owned()
        )),
        "fewer bytes"
    );
    assert_eq!(
        buffers.write(input, Data::Zeroed(12)),
        Err(RunError::BadBuffer(
            "12 bytes written to buffer 0 of its set, of 8".to_owned()
        )),
        "more bytes"
    );
    assert_eq!(
        buffers.dispatch(&[Step::Copy {
            from: input,
            to: input
        }]),
        Err(RunError::BadBuffer(
            "buffer 0 of its set copied onto itself".to_owned()
        )),
        "onto itself"
    );
    assert_eq!(
        buffers.dispatch(&[Step::Copy {
            from: input,
            to: short
        }]),
        Err(RunError::BadBuffer(
            "buffer 0 of its set, of 8 bytes, copied onto buffer 2, of 4".to_owned()
        )),
        "onto a smaller buffer"
    );
    let bound = buffers
        .bind(&square, &[(0, 0, input), (0, 1, out)])
        .expect("bound");
    assert_eq!(
        buffers.dispatch(&[
            Step::Pass(&bound, Workgroups(1, 1, 1)),
            Step::Pass(&bound, Workgroups(1, 65_536, 1)),
        ]),
        Err(RunError::TooManyWorkgroups {
            adapter: gpu().adapter().to_owned(),
            asked: Workgroups(1, 65_536, 1),
            limit: 65_535
        }),
        "too many workgroups in the second pass"
    );
    assert_eq!(
        buffers.bytes(out),
        Ok(vec![0; 8]),
        "nothing dispatched: every step is checked before any is encoded"
    );
}

#[test]
fn says_the_device_s_refusal_of_each_call_on_a_destroyed_buffer() {
    let square = kernel(SQUARE);
    let mut buffers = Buffers::new(gpu());
    let gone = buffers.add(Data::F32(&[1.0])).expect("a buffer");
    let kept = buffers.add(Data::Zeroed(4)).expect("a buffer");
    let bound = buffers
        .bind(&square, &[(0, 0, gone), (0, 1, kept)])
        .expect("bound");
    buffers.held.first().expect("the first buffer").0.destroy();
    // wgpu-core's words for each call, which its version decides (finding A5-10 of the
    // second deep review of WGSL block 1).
    let refused = |error: Result<(), RunError>, call: &str, why: &str| {
        assert_eq!(
            error.map_err(|refused| refused.to_string()),
            Err(format!("the device refused on {}: {why}", gpu().adapter())),
            "{call}, whole"
        );
    };
    refused(
        buffers.write(gone, Data::F32(&[2.0])),
        "values written",
        "Validation Error\\u{a}\\u{a}Caused by:\\u{a}  In Queue::write_buffer\\u{a}    Buffer with '' label has been destroyed\\u{a}",
    );
    refused(
        buffers.write(gone, Data::Zeroed(4)),
        "zeros written",
        "Validation Error\\u{a}\\u{a}Caused by:\\u{a}  In Queue::submit\\u{a}    Buffer with '' label has been destroyed\\u{a}",
    );
    refused(
        buffers
            .bind(&square, &[(0, 0, gone), (0, 1, kept)])
            .map(drop),
        "bound",
        "Validation Error\\u{a}\\u{a}Caused by:\\u{a}  In Device::create_bind_group\\u{a}    Buffer with '' label has been destroyed\\u{a}",
    );
    refused(
        buffers.dispatch(&[Step::Pass(&bound, Workgroups(1, 1, 1))]),
        "a pass",
        "Validation Error\\u{a}\\u{a}Caused by:\\u{a}  In Queue::submit\\u{a}    In a dispatch command, indirect:false\\u{a}      Buffer with '' label has been destroyed\\u{a}",
    );
    refused(
        buffers.dispatch(&[Step::Copy {
            from: gone,
            to: kept,
        }]),
        "a copy",
        "Validation Error\\u{a}\\u{a}Caused by:\\u{a}  In Queue::submit\\u{a}    Buffer with '' label has been destroyed\\u{a}",
    );
    refused(
        buffers.bytes(gone).map(drop),
        "read back",
        "Validation Error\\u{a}\\u{a}Caused by:\\u{a}  In Queue::submit\\u{a}    Buffer with '' label has been destroyed\\u{a}",
    );
    assert_eq!(
        buffers.check(kept, Values::F32(&[0.0]), &Tolerance::Exact, None),
        Ok(()),
        "the other buffer, untouched by every refused call"
    );
}

#[test]
fn says_the_device_s_refusal_of_a_buffer_once_it_is_destroyed() {
    let own = own_gpu(Limits::WebGpu);
    let mut buffers = Buffers::new(&own);
    own.device.destroy();
    assert_eq!(
        buffers
            .add(Data::F32(&[1.0]))
            .map(drop)
            .map_err(|refused| refused.to_string()),
        Err(format!(
            "the device refused on {}: Validation Error\\u{{a}}\\u{{a}}Caused by:\\u{{a}}  In Queue::write_buffer\\u{{a}}    Buffer with '' label is invalid\\u{{a}}",
            own.adapter()
        )),
        "a buffer added on a destroyed device, whole"
    );
}

// A stress test of a race `Mapped` rules out by its type (it can only be waited for): with a
// callback taken as fired once the poll returned, it failed in about 35% of runs on an Apple
// M2 Pro (the record of tooling/wgsl/README.md), so the race is real. One run proves nothing
// by passing; the repetitions that record dates do.
#[test]
fn reads_back_from_many_threads_sharing_the_device() {
    std::thread::scope(|scope| {
        for thread in 0..16_u32 {
            let _reader = scope.spawn(move || {
                let mut buffers = Buffers::new(gpu());
                let values = [thread, thread.wrapping_add(1)];
                let held = buffers.add(Data::U32(&values)).expect("a buffer");
                for _ in 0..60_u32 {
                    assert_eq!(
                        buffers.check(held, Values::U32(&values), &Tolerance::Exact, None),
                        Ok(()),
                        "thread {thread}: each read gets its own callback"
                    );
                }
            });
        }
    });
}

#[test]
fn names_the_buffer_of_its_set_a_check_finds_no_match_in() {
    // A check of a set's buffer names it by its order in the set, from 0, where a check of a
    // kernel's outputs names its binding (finding A8-4 of the second deep review of WGSL
    // block 1): the fourth buffer added is buffer 3.
    let mut buffers = Buffers::new(gpu());
    let added: Vec<BufferId> = (0..4_u32)
        .map(|_| buffers.add(Data::Zeroed(4)).expect("a buffer"))
        .collect();
    let fourth = *added.last().expect("four buffers");
    assert_eq!(
        buffers
            .check(fourth, Values::U32(&[0, 0]), &Tolerance::Exact, None)
            .map_err(|mismatch| mismatch.to_string()),
        Err(
            "buffer 3 of its set: different lengths: 1 values compared with a reference of 2"
                .to_owned()
        ),
        "the place a real check names, then why"
    );
    assert_eq!(
        buffers.check(
            fourth,
            Values::U32(&[0]),
            &Tolerance::ulps(1, "a unit").expect("a tolerance"),
            None
        ),
        Err(inside(
            fourth,
            Mismatch::BadTolerance(
                "a tolerance on u32: only f32 values take one, the others are compared bit for bit"
                    .to_owned()
            )
        )),
        "a tolerance that cannot apply, placed too"
    );
}

#[test]
fn shows_a_buffer_s_place_on_one_line() {
    assert_eq!(
        inside(
            BufferId { owner: 1, index: 3 },
            Mismatch::Lengths {
                actual: 0,
                expected: 1
            }
        )
        .to_string(),
        "buffer 3 of its set: different lengths: 0 values compared with a reference of 1",
        "the place, then why"
    );
}

/// `source` with the tier `name` declared on its first line.
fn declaring(name: &str, source: &str) -> String {
    format!("// tier: {name}\n{source}")
}

/// What a check of a buffer proven exact within a tolerance says.
fn exact_only() -> Mismatch {
    Mismatch::BadTolerance(
        "a tolerance for values proven exact, compared bit for bit: put by the test, or \
         computed from such values by kernels whose shaders all declare that tier"
            .to_owned(),
    )
}

#[test]
fn holds_values_proven_exact_to_bit_for_bit_along_a_chain() {
    // A pass writes what may be said of its kernel and of every buffer it binds, the weakest;
    // a copy carries its source's; values the test put are exact. Only values proven exact
    // refuse a tolerance.
    let measured = kernel(&declaring("measured", SQUARE));
    let exact_square = kernel(&declaring("exact", SQUARE));
    let exact_shift = kernel(&declaring("exact", OFFSET));
    assert_eq!(
        (exact_square.tier(), measured.tier(), kernel(SQUARE).tier()),
        (Some(Tier::Exact), Some(Tier::Measured), None),
        "each kernel's declared tier"
    );
    let mut buffers = Buffers::new(gpu());
    let input = buffers
        .add(Data::F32(&[1.0, 2.0, 3.0, -4.0]))
        .expect("a buffer");
    let by = buffers.add(Data::F32(&offset(0.5))).expect("a buffer");
    let [exact_out, shifted, loose, loose_shifted, copied, undeclared] =
        [(); 6].map(|()| buffers.add(Data::Zeroed(16)).expect("a buffer"));
    let bound = [
        buffers.bind(&exact_square, &[(0, 0, input), (0, 1, exact_out)]),
        buffers.bind(
            &exact_shift,
            &[(0, 0, by), (0, 1, exact_out), (0, 2, shifted)],
        ),
        buffers.bind(&measured, &[(0, 0, input), (0, 1, loose)]),
        buffers.bind(
            &exact_shift,
            &[(0, 0, by), (0, 1, loose), (0, 2, loose_shifted)],
        ),
        buffers.bind(&kernel(SQUARE), &[(0, 0, input), (0, 1, undeclared)]),
    ]
    .map(|bound| bound.expect("bound"));
    let mut steps: Vec<Step<'_>> = bound
        .iter()
        .map(|bound| Step::Pass(bound, Workgroups(1, 1, 1)))
        .collect();
    steps.push(Step::Copy {
        from: shifted,
        to: copied,
    });
    buffers.dispatch(&steps).expect("one submission");
    let ulp = Tolerance::ulps(1, "a unit").expect("a tolerance");
    let squares = [1.0, 4.0, 9.0, 16.0];
    let plus_half = [1.5, 4.5, 9.5, 16.5];
    for (id, expected, refused, what) in [
        (input, [1.0, 2.0, 3.0, -4.0], true, "put by the test"),
        (
            exact_out,
            squares,
            true,
            "an exact kernel over the test's values",
        ),
        (
            shifted,
            plus_half,
            true,
            "exact kernels only, along the chain",
        ),
        (copied, plus_half, true, "a copy of exact values"),
        (loose, squares, false, "a measured kernel"),
        (
            loose_shifted,
            plus_half,
            false,
            "an exact kernel over measured values",
        ),
        (undeclared, squares, false, "a kernel that declares no tier"),
    ] {
        assert_eq!(
            buffers.check(id, Values::F32(&expected), &ulp, None),
            if refused {
                Err(inside(id, exact_only()))
            } else {
                Ok(())
            },
            "{what}"
        );
        assert_eq!(
            buffers.check(id, Values::F32(&expected), &Tolerance::Exact, None),
            Ok(()),
            "{what}: bit for bit, always"
        );
    }
    buffers.write(loose, Data::F32(&squares)).expect("written");
    assert_eq!(
        buffers.check(loose, Values::F32(&squares), &ulp, None),
        Err(inside(loose, exact_only())),
        "values the test wrote over measured ones are exact again"
    );
}

#[test]
fn carries_what_may_be_said_of_values_through_passes_and_copies() {
    use Tier::{Exact, Measured};
    let read = only_binding("read> held: array<u32>");
    let write = only_binding("read_write> held: array<u32>");
    let pass = [(read, 0_usize), (write, 1_usize)];
    for (tier, before, after) in [
        (
            Some(Exact),
            [Some(Exact), Some(Exact)],
            [Some(Exact), Some(Exact)],
        ),
        (
            Some(Exact),
            [Some(Measured), Some(Exact)],
            [Some(Measured), Some(Measured)],
        ),
        (
            Some(Measured),
            [Some(Exact), Some(Exact)],
            [Some(Exact), Some(Measured)],
        ),
        (None, [Some(Exact), Some(Exact)], [Some(Exact), None]),
        (Some(Exact), [None, Some(Exact)], [None, None]),
        // What the written buffer held before counts too: the kernel may read it.
        (
            Some(Exact),
            [Some(Exact), Some(Measured)],
            [Some(Exact), Some(Measured)],
        ),
    ] {
        assert_eq!(
            proofs_after(before.to_vec(), &[Effect::Pass(&pass, tier)]),
            Ok(after.to_vec()),
            "{tier:?} over {before:?}"
        );
    }
    assert_eq!(
        proofs_after(
            vec![Some(Measured), Some(Exact)],
            &[Effect::Copy { from: 0, to: 1 }]
        ),
        Ok(vec![Some(Measured), Some(Measured)]),
        "a copy carries its source's"
    );
    for effect in [
        Effect::Pass(&pass, Some(Exact)),
        Effect::Copy { from: 1, to: 0 },
        Effect::Copy { from: 0, to: 1 },
    ] {
        assert_eq!(
            proofs_after(vec![Some(Exact)], &[effect]),
            Err(foreign()),
            "{effect:?}: a place that is none of the set's"
        );
    }
}
