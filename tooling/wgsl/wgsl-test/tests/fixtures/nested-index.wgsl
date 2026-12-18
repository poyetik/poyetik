// Nested indices of a storage array, each a load of an access in naga's tree (finding M05 of
// the fourth catch-up deep review of the WGSL proof suite): a seed of the validate fuzz target.
// tier: not-guaranteed
@group(0) @binding(0) var<storage, read_write> o: array<u32>;

@compute @workgroup_size(1)
fn main() {
    o[0u] = o[o[o[0u]]];
}
