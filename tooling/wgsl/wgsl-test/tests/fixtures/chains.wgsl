// Chains of `if` along their `else` branches in each form naga's tree does not tell apart:
// links of `else if`, an `if` alone in an `else` block, and a short-circuit, which naga lowers
// to an `if` (pass 4b of the fourth deep review of the WGSL proof suite's catch-up, its finding
// C4b-39): a seed of the validate fuzz target, whose oracle bounds each source's chains by its
// `else` blocks.
// tier: not-guaranteed
fn f(p: bool, q: bool) -> u32 {
    var x = 0u;
    if p {
        x = 1u;
    } else if q {
        x = 2u;
    } else {
        if p && q {
            x = 3u;
        } else {
            if p || q {
                x = 4u;
            } else {
                let t = p && q;
                x = select(5u, 6u, t);
            }
        }
    }
    return x;
}
