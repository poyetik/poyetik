// Invalid on purpose: a loop with no way out, which WGSL refuses as obviously infinite and
// naga's validator does not. xtask's WGSL gate requires this file to stay refused.
// tier: not-guaranteed
@compute @workgroup_size(1)
fn main() {
    loop {}
}
