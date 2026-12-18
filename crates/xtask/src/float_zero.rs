//! The zero tests gate (#24 step 195): every float test of the shipped WebAssembly modules
//! a host's flush mode can answer otherwise against a constant (`spec/engine-design.md`,
//! decision 11), a comparison with a zero, a subnormal or the smallest normal, or a class
//! test of a zero or a subnormal, is reviewed in `float-zero-tests.txt`, and every review is
//! current.
//!
//! It reads no comparison of two values, though a flush changes its answer when either is
//! subnormal: what keeps that answer the same on every host is decision 11's flush points,
//! which keep the engine's stored values out of the subnormal range, and the host-mode laws,
//! which compare the state across hosts.
//!
//! The tests are found by [`float_tests`] in the IR each crate of a
//! module was optimized to, kept only in the functions the module links
//! ([`linked_functions`]), and named by their stable keys
//! ([`FloatTest::key`]). A review holds a test's key, its predicate, its kind and how many
//! such tests the function holds in the module that holds the most, so that a new test of
//! the same kind in a reviewed function is refused too.
//!
//! Its known limits, each left to review:
//! - a review of a shared function that is not inlined (libm's `floor`, `sqrt`) rests on
//!   the callers it was written for, which the gate does not read, so a new caller changes
//!   no count (#24 step 265 keys those reviews by their call pairs);
//! - a test replaced by another of the same predicate and kind in the same function keeps
//!   the count, and passes;
//! - a count is of the copies a module holds, so it can move with inlining in a crate other
//!   than the reviewed function's;
//! - a rounding intrinsic (`llvm.floor`, `llvm.trunc` and the like) can answer a subnormal
//!   operand otherwise on a flushing host (the floor of a negative one: -1, or -0 once
//!   flushed), and is not read (#24 step 263).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::ir::{FloatTest, float_tests, linked_functions};
use crate::runner::Runner;
use crate::steps::{Cmd, Dir, Failure};
use crate::workspace::PACKAGES;

/// The register of reviewed float tests, at the root of the repository.
pub(crate) const ZERO_TESTS_REGISTER: &str = "float-zero-tests.txt";

/// What a review names: a function's key, the test's predicate and its kind's name.
type Reviewed = (String, String, String);

/// The reviews of `register`, each what it names and how many such tests the function holds
/// in the module that holds the most ([`review_lines`]).
///
/// # Errors
///
/// Returns the first line [`review_lines`] refuses.
fn reviews(register: &str) -> Result<BTreeMap<Reviewed, u32>, Failure> {
    Ok(review_lines(ZERO_TESTS_REGISTER, register)?
        .into_iter()
        .map(|review| (review.named, review.count))
        .collect())
}

/// One review of the zero tests register, as [`review_lines`] reads it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Review<'a> {
    /// Its line, from 1.
    pub(crate) line: usize,
    /// What it names: the function's key, the predicate and the kind.
    pub(crate) named: Reviewed,
    /// How many such tests the function holds in the module that holds the most.
    pub(crate) count: u32,
    /// Why the test answers alike on every host.
    pub(crate) reason: &'a str,
}

/// The reviews of `register`, read from the file `path`, the one reader of its lines (the zero tests gate's, and the
/// names gate's, [`register_names_gate`](crate::register_names_gate)): one a line, as
/// `<key> | <predicate> | <kind> | <count> -- <reason>`, with lines starting `# ` (or a lone
/// `#`) as comments.
///
/// # Errors
///
/// Returns, with its line number, a line in no other form: a blank line, a field missing or
/// empty, a count that is not a positive decimal written as such (no sign, no leading zero),
/// a reason missing, or a review repeated.
pub(crate) fn review_lines<'a>(path: &str, register: &'a str) -> Result<Vec<Review<'a>>, Failure> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for (number, line) in (1_usize..).zip(register.lines()) {
        if line == "#" || line.starts_with("# ") {
            continue;
        }
        let refused = |why: &str| {
            Failure::from(format!(
                "{path}:{number}: {why}: the form is `<key> | <predicate> | \
                 <kind> | <count> -- <reason>`"
            ))
        };
        let (fields, reason) = line
            .split_once(" -- ")
            .ok_or_else(|| refused("a review with no reason"))?;
        let parts: Vec<&str> = fields.split(" | ").collect();
        let [key, predicate, kind, count] = parts.as_slice() else {
            return Err(refused("a review that is not four fields"));
        };
        if [key, predicate, kind, &reason]
            .iter()
            .any(|field| field.trim().is_empty())
        {
            return Err(refused("a review with an empty field"));
        }
        let count = count
            .parse::<u32>()
            .ok()
            .filter(|parsed| *parsed > 0 && parsed.to_string() == *count)
            .ok_or_else(|| refused("a count that is not a positive decimal"))?;
        let named = (
            (*key).to_owned(),
            (*predicate).to_owned(),
            (*kind).to_owned(),
        );
        if !seen.insert(named.clone()) {
            return Err(refused("a review repeated"));
        }
        found.push(Review {
            line: number,
            named,
            count,
            reason,
        });
    }
    Ok(found)
}

/// Holds the float tests of the modules to their reviews.
///
/// `modules` holds each module's label (`engine-64`) and the tests found in the functions it
/// links. Every test is counted per module by what a review names; the most any module holds
/// must be the review's count.
///
/// # Errors
///
/// Returns a failure listing each test no review names, each review whose count is not the
/// most a module holds (with that module), and each review no module's test matches (stale),
/// or the register's first malformed line.
pub(crate) fn zero_tests_gate(
    modules: &[(String, Vec<FloatTest>)],
    register: &str,
) -> Result<(), Failure> {
    let reviewed = reviews(register)?;
    let mut most: BTreeMap<Reviewed, (u32, &str)> = BTreeMap::new();
    for (module, tests) in modules {
        let mut counted: BTreeMap<Reviewed, u32> = BTreeMap::new();
        for float in tests {
            let named = (
                float.key(),
                float.predicate.clone(),
                float.tested.name().to_owned(),
            );
            let count = counted.entry(named).or_insert(0);
            *count = count.saturating_add(1);
        }
        for (named, count) in counted {
            let entry = most.entry(named).or_insert((0, module.as_str()));
            if count > entry.0 {
                *entry = (count, module.as_str());
            }
        }
    }
    let mut problems = Vec::new();
    for ((key, predicate, kind), (count, module)) in &most {
        match reviewed.get(&(key.clone(), predicate.clone(), kind.clone())) {
            None => problems.push(format!(
                "unreviewed: {key} | {predicate} | {kind} | {count} (in {module})"
            )),
            Some(reviewed) if reviewed != count => problems.push(format!(
                "a count that changed: {key} | {predicate} | {kind}: {count} in {module}, \
                 {reviewed} reviewed"
            )),
            Some(_) => {}
        }
    }
    for (key, predicate, kind) in reviewed.keys() {
        if !most.contains_key(&(key.clone(), predicate.clone(), kind.clone())) {
            problems.push(format!(
                "a stale review: {key} | {predicate} | {kind}: no module links such a test"
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Failure {
            summary: format!(
                "{} float tests of a zero, a subnormal or the smallest normal differ from their \
                 reviews in {ZERO_TESTS_REGISTER}",
                problems.len()
            ),
            details: problems,
            usage: false,
        })
    }
}

/// The one line declaring a module's crate's kinds, in its manifest's `[lib]` table
/// ([`module_crate_types_gate`]).
const MODULE_CRATE_TYPES: &str = "crate-type = [\"cdylib\", \"rlib\"]";

/// Requires the manifest of each module's crate ([`module_packages`]) to declare its library
/// as both kinds of crate, [`MODULE_CRATE_TYPES`] under `[lib]`, the one form read.
///
/// The zero tests gate reads the IR of each crate of a module ([`zero_tests`]): that holds
/// only while no link-time optimization merges them, and cargo builds a crate of both kinds,
/// `cdylib` and `rlib`, without the workspace's LTO (the release profile's comment in
/// `Cargo.toml`). `manifests` are the tracked manifests, path and text. Any other line naming
/// a crate type, in the `[lib]` table or elsewhere (`[[lib]]`, `[ lib ]`, `[lib] # …`, an
/// inline `lib = { … }`, a dotted key), another spelling of the key (`crate_type`, quoted), a
/// comment after it or naming it, another list or one written on several lines, is refused
/// as another form, quoted, never read as absent; so is the one line written twice.
///
/// # Errors
///
/// Returns each module's crate whose manifest is missing or declares no crate type, and each
/// line of one that names a crate type in another form than the one line, or names it again.
pub(crate) fn module_crate_types_gate(manifests: &[(String, String)]) -> Result<(), Failure> {
    let mut problems = Vec::new();
    for dir in module_packages() {
        let path = format!("{dir}/Cargo.toml");
        let Some((_, text)) = manifests.iter().find(|(manifest, _)| *manifest == path) else {
            problems.push(format!("{path}: no manifest of the module's crate"));
            continue;
        };
        let remedy = format!(
            ": declare `{MODULE_CRATE_TYPES}` under `[lib]`, the one form read, since the zero \
             tests gate reads the IR of each crate of a module, which cargo builds without LTO \
             for a crate of both kinds"
        );
        let mut table = "";
        // Whether the one line was read, and whether any line names a crate type.
        let (mut held, mut named) = (false, false);
        for (number, line) in (1_usize..).zip(text.lines()) {
            if line.starts_with('[') {
                table = line;
            }
            if !(line.contains("crate-type") || line.contains("crate_type")) {
                continue;
            }
            named = true;
            if table == "[lib]" && line == MODULE_CRATE_TYPES && !held {
                held = true;
            } else if table == "[lib]" && line == MODULE_CRATE_TYPES {
                problems.push(format!(
                    "{path}:{number}: the crate types declared again{remedy}"
                ));
            } else {
                problems.push(format!(
                    "{path}:{number}: `{line}` names a crate type in another form{remedy}"
                ));
            }
        }
        if !named {
            problems.push(format!("{path}: no crate type{remedy}"));
        }
    }
    crate::steps::step_verdict(problems)
}

/// The packages that build a WebAssembly module: those of [`PACKAGES`] whose checks prove
/// its build reproducible (`test:reproducible`), each of which has `test:ir` too, in order.
pub(crate) fn module_packages() -> Vec<&'static str> {
    PACKAGES
        .iter()
        .filter(|package| package.checks.contains(&"test:reproducible"))
        .map(|package| package.dir)
        .collect()
}

/// The command that builds the modules of the package in `dir` with their IR emitted,
/// printing one line for each (`pnpm test:ir`), pnpm's own lines silenced.
fn ir_command(dir: &'static str) -> Cmd {
    Cmd::new("pnpm", &["--silent", "test:ir"], Dir::Package(dir))
}

/// One module built with its IR emitted, as `pnpm test:ir` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IrBuild {
    /// The module's file in its package's `dist/` (`engine-64.wasm`), which names it.
    file: String,
    /// The path of the module built with its IR.
    wasm: String,
    /// The paths of its crates' IR.
    ir: Vec<String>,
}

/// The modules `pnpm test:ir` printed in `dir`: each line one JSON object holding exactly
/// `file` and `wasm`, strings, and `ir`, an array of strings.
///
/// # Errors
///
/// Returns a failure naming `dir` and the line for a line in any other form, or for no line
/// at all (a package builds at least one module).
fn ir_builds(dir: &str, output: &str) -> Result<Vec<IrBuild>, Failure> {
    let mut builds = Vec::new();
    for line in output.lines() {
        let refused = || {
            Failure::from(format!(
                "pnpm test:ir in {dir} printed a line that is not a module's IR: {line}"
            ))
        };
        let value: serde_json::Value = serde_json::from_str(line).map_err(|_| refused())?;
        let object = value
            .as_object()
            .filter(|object| object.len() == 3)
            .ok_or_else(refused)?;
        let text = |key: &str| {
            object
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let ir = object
            .get("ir")
            .and_then(serde_json::Value::as_array)
            .and_then(|paths| {
                paths
                    .iter()
                    .map(|path| path.as_str().map(str::to_owned))
                    .collect::<Option<Vec<String>>>()
            });
        let (Some(file), Some(wasm), Some(ir)) = (text("file"), text("wasm"), ir) else {
            return Err(refused());
        };
        builds.push(IrBuild { file, wasm, ir });
    }
    if builds.is_empty() {
        return Err(Failure::from(format!(
            "pnpm test:ir in {dir} printed no module"
        )));
    }
    Ok(builds)
}

/// The float tests of the functions `build`'s module links, found in its IR.
///
/// # Errors
///
/// Returns a failure naming the file for a module or an IR file that cannot be read or
/// is in a form the readers refuse.
fn linked_tests(runner: &mut dyn Runner, build: &IrBuild) -> Result<Vec<FloatTest>, Failure> {
    let bytes = runner
        .read_bytes(&build.wasm)
        .map_err(|error| Failure::from(format!("cannot read {}: {error}", build.wasm)))?;
    let linked: BTreeSet<String> = linked_functions(&bytes)
        .map_err(|why| Failure::from(format!("{}: {why}", build.wasm)))?
        .into_iter()
        .collect();
    let mut tests = Vec::new();
    for path in &build.ir {
        let text = runner
            .read(path)
            .map_err(|error| Failure::from(format!("cannot read {path}: {error}")))?;
        let found = float_tests(&text).map_err(|why| Failure::from(format!("{path}: {why}")))?;
        tests.extend(
            found
                .into_iter()
                .filter(|float| linked.contains(&float.function)),
        );
    }
    Ok(tests)
}

/// Builds every WebAssembly module with its IR emitted (`pnpm test:ir` in each package of
/// [`module_packages`], which proves each the same bytes as its build), reads the float
/// tests of the functions each links, and holds them to their reviews
/// ([`zero_tests_gate`]).
///
/// # Errors
///
/// Returns a failure when a build fails or prints what [`ir_builds`] refuses, when a file
/// cannot be read or is refused ([`linked_tests`]), when the register cannot be read, or
/// what the gate returns.
pub(crate) fn zero_tests(runner: &mut dyn Runner) -> Result<(), Failure> {
    let mut modules = Vec::new();
    for dir in module_packages() {
        let output = runner.capture(&ir_command(dir)).map_err(|failure| {
            Failure::from(format!(
                "the IR build of the modules of {dir} failed: {failure}"
            ))
        })?;
        for build in ir_builds(dir, &output)? {
            let tests = linked_tests(runner, &build)?;
            modules.push((build.file, tests));
        }
    }
    let register = runner
        .read(ZERO_TESTS_REGISTER)
        .map_err(|error| Failure::from(format!("cannot read {ZERO_TESTS_REGISTER}: {error}")))?;
    zero_tests_gate(&modules, &register)
}

#[cfg(test)]
#[path = "float_zero_tests.rs"]
mod tests;
