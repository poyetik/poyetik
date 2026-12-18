// A chain of lets, each an addition of the one before: naga keeps a let's handle and reads
// it again at each use, and its writers print the let's name there (finding L4-1 of the
// light review of the fourth catch-up deep review's fixes of the WGSL proof suite): a seed of
// the validate fuzz target, its height the same at any length.
// tier: not-guaranteed
fn f(x: u32) -> u32 {
    let a = x + x;
    let b = a + a;
    let c = b + b;
    let d = c + c;
    return d + d;
}
