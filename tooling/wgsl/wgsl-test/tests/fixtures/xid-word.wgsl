// A word naga's lexer reads though it is no alphanumeric character, `℘` (U+2118, an
// Other_ID_Start), before a `<` (finding M04 of the fourth catch-up deep review of the WGSL
// proof suite): a seed of the validate fuzz target.
// tier: not-guaranteed
fn f(℘: u32, y: u32) -> bool {
    return ℘ < y;
}
