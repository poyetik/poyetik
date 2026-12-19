// A chain of lets, each an addition of the one before: naga keeps a let's handle and reads it again
// at each use, and its writers print the let's name there (the light review of the fixes of the
// fourth deep review of the WGSL proof suite): a seed of the validate fuzz target, its height the
// same at any length.
// tier: not-guaranteed
fn f(x: u32) -> u32 {
    let a = x + x;
    let b = a + a;
    let c = b + b;
    let d = c + c;
    return d + d;
}
