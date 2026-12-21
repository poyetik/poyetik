//! Project automation for Poyetik.
//!
//! `cargo xtask check` runs every quality check of the repository, in order, and stops
//! at the first failure, mutation testing only the changes ([`Mode::Changes`]).
//! `cargo xtask check --light`, which the pre-push hook runs, checks what the changes reach
//! and tests no mutant, building those of the changed lines only to refuse an unviable one
//! left unreviewed. `cargo xtask check --full` runs every mutant
//! ([`Mode::Full`]); CI runs it. A green default check proves less than a green full check: see
//! [`Mode`]. The measured choices behind the check's speed are recorded, dated, in the
//! crate's `README.md`.

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]

extern crate alloc;

mod actions;
mod apt;
mod changes;
mod citations;
mod cli;
mod commit_citations;
mod commits;
mod conflicts;
mod constructors;
mod corpus;
mod counts;
mod coverage;
mod decimals;
mod dependencies;
mod equality;
mod exact_errors;
mod float;
mod float_zero;
mod hermetic;
mod hints;
mod history;
mod ir;
mod licenses;
mod light;
mod loaded_files;
mod logical_text;
mod math_layer;
mod parts;
mod preflight;
mod proof_record;
mod release;
mod rest_figures;
mod retired;
mod reviews;
mod runner;
mod rust_source;
mod split_boxes;
mod steps;
mod supply_chain;
mod test_code;
mod test_order;
mod tied;
mod unsafety;
mod vendored;
mod vocabulary;
mod wgsl;
mod workflow;
mod workspace;

pub use actions::{NAMED_REGISTERS, duration_text, readme_gate, run_steps, run_steps_then};
pub use apt::{
    PARTIAL, PREFERENCE, SNAPSHOT, SNAPSHOT_PACKAGES, SOURCE_FILE, TREE, UPDATE, apt_install,
    asked_packages, snapshot_url, source_line,
};
pub use changes::{LOCK_FILE, MUTATE_EVERYTHING_WHEN, WORKSPACE_DEPENDENCIES, new_file_diff};
pub use citations::{ROADMAP_BOARD, citation_gate, citation_sources};
pub use cli::{
    BestEffort, CONFORMANCE_RECORD, Revision, SPENT_OPTION, SPENT_RECORD, Target, USAGE,
    bless_benchmarks_steps, bless_command, bless_step, cli, conformance_command, file_at,
    mutants_steps, mutation_target,
};
pub use commit_citations::{
    CITATIONS_SINCE, DEPENDABOT_SIGN_OFF, breaking_marks_gate, changelog_at_command,
    changelog_commits_command, citations_gate, citations_log_command, commit_hashes_gate,
    marked_commits, released_history_gate,
};
pub use commits::{
    CI_MARKER, CI_MARKER_EXEMPT, CI_PARTS_MARKER, COMMIT_HEADER_MAX, COMMIT_SCOPE_EXTRAS,
    COMMIT_TYPES, CiMode, SCOPES_SINCE, SKIP_MARKER_EXEMPT, ci_marker, ci_mode, ci_outputs,
    ci_parts, ci_parts_marker, commit_msg_gate, commit_scopes, matrix_parts, nameable_parts,
    named_parts, skip_marker,
};
pub use conflicts::{GIT_ATTRIBUTES, MARKER_SIZE, binary_suffixes, conflict_marker_gate};
pub use constructors::delegating_new_gate;
pub use corpus::{
    CORPUS_CRATES, CORPUS_EXEMPT, CORPUS_INPUTS, CORPUS_MISSED, CORPUS_MUTANTS_OUT, CORPUS_MUTATED,
    CORPUS_NOT_MUTATED, CORPUS_TEST, CORPUS_TEST_TIMEOUT, corpus_baseline_command, corpus_gate,
    corpus_mutants_command, corpus_reached, corpus_sources_gate, corpus_steps,
};
pub use counts::list_counts_gate;
pub use coverage::{TreeState, coverage_gate, tree_gate, ts_coverage_gate};
pub use decimals::decimals_gate;
pub use dependencies::{
    BIT_DEFINING, BUILD_TIME_REVIEWED, CARGO_CONFIG, DEPENDENCIES_REVIEWED, NPM_FIELDS,
    build_time_gate, dependency_gate, features_gate, library_gate, merged_metadata,
    metadata_command, pin_gate, resolved_metadata_command, shared_tests_gate, shared_versions_gate,
    wgsl_standalone_gate,
};
pub use equality::{
    FLOAT_EQUALITY_REVIEWED, SHARED_NAMES_REVIEWED, exported_names_gate, float_equality_gate,
};
pub use exact_errors::{INEXACT_ERRORS, exact_errors_gate};
pub use float::{
    CLIPPY_TOML, DETERMINISTIC_FLOAT_METHODS, FLOAT_ITEM_MACROS, FLOAT_SOURCES, FloatMethod,
    Release, audit_float_macro, float_gate, parse_float_methods, parse_release,
};
pub use hermetic::{PROCESS_STARTS, SCRIPT_STARTS, STARTS_FILE, StartKind, hermetic_git_gate};
pub use hints::{HINT_OPENING, README_HINT_OPENING, RUNNABLE_PREFIXES, runnable_hints_gate};
pub use history::{
    BREAKING_ENTRY, BREAKING_SINCE, CHANGELOG_SINCE, breaking_bang_gate, breaking_log_command,
    changes_behavior, history_commands, history_gate, history_pins, pins_command, pins_gate,
    pre_push_gate,
};
pub use licenses::{
    APPS, APPS_LICENSE, EXPORTS_NOTICES, LICENSE_CONTROLS, LICENSE_FILES, LICENSE_STATEMENTS,
    OPEN_LICENSE, SHIPPED_LICENSES, TOOLING_EXCEPTIONS, TOOLING_EXTRA_LICENSES, license_gate,
    license_of, part_license_gate,
};
pub use loaded_files::{Loaded, LoadedCommand, loaded_files_commands, loaded_files_gate};
pub use math_layer::{
    BOX_CODE, BOX_CRATES, BOX_FLOAT_FORBID, BOX_FORBIDDEN_NAMES, BOX_ROOT,
    ENGINE_ARITHMETIC_FORBID, ENGINE_CODE, ENGINE_FORBIDDEN_NAMES, ENGINE_ROOT, MATH_LAYER_FILE,
    MATH_LAYER_NAMED, MATH_LAYER_SOURCES, REDUCTION_NAMES, VISUAL_BOX_ROOT, box_dependencies_gate,
    indirect_math_gate, math_layer_gate, named_sources_gate,
};
pub use parts::{
    MUTATION_SHARDS, PLATFORM_PARTS, Part, SHARD_REPORTS, STRYKER_ARTIFACT, Setup, Shard,
    UNVIABLE_ARTIFACT, apart_mutation, apart_unviable_report, full_parts, half_report,
    half_reports, part_steps, parts_gate, parts_gate_of, preparation_steps, shard_unviable_report,
};
pub use preflight::{
    BUILT_FROM_SOURCE, CARGO_CONFIG_FILE, Environment, GPU_LOCK, GPU_MANIFEST, GpuDriver, Install,
    LIBRARY_PATH_VARIABLES, LibraryRoots, MutationRun, NODE_FLOOR, Need,
    PACKAGE_MANAGER_HASH_DIGITS, PINNED_TOOLS, Preflight, REFUSED_GPU_PREFIXES,
    REFUSED_GPU_VARIABLES, REFUSED_LOADER_PREFIXES, REFUSED_LOADER_VARIABLES,
    REFUSED_RUNTIME_PREFIXES, REFUSED_RUNTIME_VARIABLES, REFUSED_TOOL_PREFIXES,
    REFUSED_TOOL_VARIABLES, REFUSED_VARIABLE_PREFIXES, REFUSED_VARIABLES, RUST_TOOLCHAIN_FILE,
    SHARED_GPU_PACKAGES, SHARED_MANIFEST_TABLES, TARGET_DIR_UNDER_MUTANTS, TOOL_CONFIGS, TOOLS,
    Tool, ToolId, WGSL_LOCK, WGSL_MANIFEST, Windows, apart_manifest_gate, cargo_config_candidates,
    cargo_config_gate, fuzz_versions_gate, nested_tool_configs_gate, node_config_candidates,
    node_release, package_manager_release, preflight_gate, refused_variable,
    shared_gpu_versions_gate, toolchain_channel,
};
pub use proof_record::{
    LINKER_DRIVER, MEASURED_BASE, PROOF_RECORD_FORMAT, PROOF_RECORD_RULES, PROOF_RECORD_TAG,
    PROOF_RECORDS, ProofRecord, TreeBytes, TreeView, filtered, hidden, unclean, unshown,
};
pub use release::{
    CARGO_TOML, CHANGE_KINDS, CHANGELOG, SAME_NAMES, SAME_OPENING, SAME_RUN, Version,
    breaking_names_gate, breaking_spellings_gate, changed_names_gate, duplicate_entries_gate,
    release_gate, released_sections_gate, removed_names_gate, unreleased_shape_gate,
};
pub use retired::{RETIRED_EXEMPT, RETIRED_PATTERNS, RETIRED_TESTS, retired_patterns_gate};
pub use reviews::{
    BYPASSES_REVIEWED, CONFORMANCE_RUNNERS, Disable, EntryForm, LinkedModule, POLICY_FIXTURES,
    SCOPE_REVIEWS, STRYKER_CONFIG, STRYKER_KEYS, STRYKER_SCRIPT, Scope, bypass_gate,
    bypass_sources, check_script, code_words, equivalent_gate, linked_conformance_gate,
    membership_gate, merged_halves, mutants_list_command, package_check_gate, package_order_gate,
    register_names_gate, scope_gate, shared_constants_gate, stryker_config_gate,
    stryker_scripts_gate, test_exports_gate, testing_helpers_gate, ts_mutation_gate, unviable_gate,
    unviable_reviews_gate,
};
pub use runner::{
    CommandFailure, Exit, Failed, GIT_KEYS_NO_GATE_READS, GIT_OUTPUT_FAMILIES, HERMETIC_GIT,
    JOBS_VARIABLE, LOCAL_GIT_VARIABLES, NEUTRAL_GIT_CONFIG, PATHSPEC_GIT_VARIABLES, Ran, Runner,
    SystemRunner, VITEST_WORKERS, WIDTH_VARIABLES, capped_args, error_reason, jobs_cap,
    jobserver_tasks, read_jobs_cap, width, width_args,
};
pub use rust_source::RustSource;
pub use split_boxes::split_boxes_gate;
pub use steps::{
    Action, BOOTSTRAP_VARIABLE, Changed, Cmd, DOC_CODES_FIXTURE, DOC_TESTS_TARGET, Dir,
    FUSED_CONFIG, FUSED_PROOF, FUSED_TARGET, FUZZ_OUTPUT, FUZZ_SEED, FUZZ_TARGETS, Failure,
    FuzzTarget, HOST_MODE_PACKAGES, INCLUDE_IGNORED, Invocation, MAX_MESSAGE_CHARS,
    MUTANT_BUILD_CONFIG, MUTANT_FAIL_FAST, MUTANT_MEMORY_LIMIT, MUTANT_NO_TESTS,
    MUTANT_TEST_RUNNER, MUTANT_TEST_TOOL, MUTANT_TIMEOUT_FLOOR, MUTANT_TIMEOUT_MARGIN, NativePart,
    OPTIMIZED_CONFIG, OPTIMIZED_PROOF, OPTIMIZED_TARGET, RUNNING_SUBCOMMANDS, Sizing, Step,
    UNCHECKED_CODE, VISUAL_CONFORMANCE, WGSL_MUTANT_MEMORY_LIMIT, WGSL_MUTANT_TEST_RUNNER,
    apart_mutants_command, apart_mutants_list_command, bootstrapped, changes_list_command,
    changes_mutants_command, check_steps, doc_codes_fixture_command, doc_tests_command,
    fused_command, fused_gate, fuzz_command, fuzz_dirs, gates_steps, host_mode_crates_gate,
    miri_command, mutant_timeout_args, mutation_preflighted, native_steps, optimized_command,
    optimized_gate, preflighted, runs_gpu_command, safe_message, scoped_apart_mutants_command,
    stryker_command, unsafe_crates, workspace_mutants_command,
};
pub use supply_chain::{
    AUDIT_CONFIG, CPU_REFERENCE, DENY_CONFIG, DENY_TOML, DEPENDABOT, DEPENDABOT_CONFIG,
    FUZZ_DENY_EXCEPTIONS, FUZZ_DENY_HEADER, FUZZ_DENY_TOML, GPU_DENY_EXCEPTIONS, GPU_DENY_HEADER,
    GPU_DENY_TOML, MINIMUM_RELEASE_AGE, NODE_LINKER, PNPM_LOCK, PNPM_SETTINGS_FILES,
    PNPM_WORKSPACE, PNPM_WORKSPACE_KEYS, RELEASE_AGE_EXCLUSIONS, ROOT_PACKAGE_JSON,
    SUPPLY_CHAIN_FILES, WGSL_DENY_EXCEPTIONS, WGSL_DENY_HEADER, WGSL_DENY_TOML,
    cpu_reference_command, cpu_reference_gate, fuzz_deny_config, gpu_deny_config,
    release_age_exclusions_gate, supply_chain_gate, wgsl_deny_config,
};
pub use test_code::{
    DOC_TESTED_KINDS, ESCAPED_ELSEWHERE, FOREIGN_WRITERS, NOT_TEST_ATTRIBUTES, SAFE_VECTORS,
    SPEC_INDEX, TARGET_KINDS, TOOL_FILES_HEADING, compile_fail_codes_gate, fuzz_targets_gate,
    reader_tests_gate, review_names_gate, review_reasons_gate, safe_vectors_gate, spec_names_gate,
    test_code_gate, test_data_gate, untested_targets_gate, unviable_names_gate,
    unviable_reasons_gate,
};
pub use test_order::{
    FAST_TEST_MILLIS, OVERRIDE_HEADER, SLOW_PRIORITY_LINE, SLOW_TEST_MILLIS,
    SLOW_TEST_SUGGESTED_MILLIS, TestName, baseline_times, nextest_configs_gate, order_suggestion,
    slow_group,
};
pub use tied::{
    DEPENDENCY_FIELDS, NODE_TYPES, README, SUMMARY_LIMIT, descriptions_gate, install_command,
    node_types_line, part_row, plain_summary, tied_versions_gate, toolchain_targets_line,
};
pub use unsafety::{
    ASSEMBLY_CALL, ASSEMBLY_FILES, ASSEMBLY_REFUSED_WORDS, DOC_TESTS_FORBID_UNSAFE_CODE,
    FORBID_UNSAFE_CODE, ONE_UNSAFE_OPERATION, REFUSED_ASSEMBLY, TEST_DECLARATION_FORM,
    TestDeclaration, UNSAFE_CODE_KEPT, UNSAFE_FILES, test_declarations, unsafe_gate,
};
pub use vocabulary::{VOCABULARY, vocabulary_gate, vocabulary_sources};
pub use wgsl::{COPIES, INVALID_SHADERS, copies_gate, wgsl_command, wgsl_gate};
pub use workflow::{
    APT_SETUP, AUDIO_SINK, JOB_TIMEOUTS, MIRI_TIMEOUT, NIGHTLY_COMPONENTS, NODE_VERSION_FILE,
    PLAYWRIGHT_OUTPUTS, RUNNER, SOFTWARE_GPU, WASM_MODULES, WINDOWS_WORKFLOW, WORKFLOW,
    WORKFLOW_CONDITIONS, WORKFLOW_PERMISSIONS, WORKFLOW_TRIGGERS, apt_source, failure_uploads,
    system_packages, windows_workflow_text, workflow_concurrency, workflow_gate, workflow_text,
};
pub use workspace::{
    ApartWorkspace, CHANGES_DIFF, CONFORMANCE_EXPORT, COVERAGE_DIR, COVERAGE_LOCALITY,
    CargoWorkspace, Checked, Coverage, CrateRole, EQUIVALENT_REVIEWED, Extent, FIXTURES, FUZZ_LOCK,
    FUZZ_MANIFEST, FUZZ_PACKAGE, FUZZ_WORKSPACE, GPU_MUTANTS_OUT, GPU_MUTANTS_REPORT,
    GPU_UNVIABLE_REPORT, GPU_WORKSPACE, INTEGRATION_BASES, INTEGRATION_BRANCH, LIBRARIES,
    LIBRARY_LINTS, Library, MAIN_BRANCH, MUTANTS_OUT, MUTATION_BASES, Measured, Mode,
    NATIVE_PACKAGES, NATIVE_TARGETS, NIGHTLY_TOOLCHAIN, NO_STD_NOT_PORTABLE, OUTPUT_SUFFIXES,
    OnFailure, PACKAGES, PORTABILITY_PACKAGES, PORTABILITY_TARGETS, Package, REMOTE, RUST_CRATES,
    Reading, RustCrate, SOURCE_KINDS, STRYKER_INCREMENTAL, SourceKind, SourceRole, UNVIABLE_REPORT,
    UNVIABLE_REVIEWED, UNVIABLE_UPLOAD, VISUAL_EXPORT, WASM_PACKAGES, WASM_TARGET,
    WGSL_MUTANTS_OUT, WGSL_MUTANTS_REPORT, WGSL_UNVIABLE_REPORT, WGSL_WORKSPACE, WINDOWS_TARGET,
    build_outputs, code_sources, crates_in, json_sources, library_lints_gate, mutation_jobs,
    needed_builds, no_std_portability_gate, package_jsons, reading_of, source_kinds,
    source_kinds_gate, stryker_sources, ts_sources, typescript_reports,
};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
