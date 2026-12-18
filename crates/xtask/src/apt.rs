//! The system packages of CI, installed from a copy of one snapshot of Ubuntu's archive that
//! the workflow caches: `cargo xtask apt-install`.
//!
//! Every job of the check's matrix installs [`SNAPSHOT_PACKAGES`] from [`TREE`], a local
//! apt repository laid out as the snapshot is ([`SNAPSHOT`] of <https://snapshot.ubuntu.com>):
//! its signed `InRelease`, the `Packages.xz` indexes it lists, and the `.deb` files of the
//! closure at their `Filename` paths. The workflow restores the tree from its cache, then
//! adds it as the only source apt prefers ([`source_line`], [`PREFERENCE`]); this command
//! fills what the tree lacks, and installs from it. apt checks every byte, as it would
//! online: the signature of `InRelease` against Ubuntu's archive key, each index against
//! the hash `InRelease` lists, each `.deb` against the SHA-256 its index lists. So a copy
//! served by the cache is the snapshot's, or apt refuses it; and since every run installs
//! from the tree, the path an outage of the snapshot takes is the one every run proves.
//!
//! What this command adds to apt's checks:
//! - it writes into the tree only what it vouches for: an index whose SHA-256 is the one
//!   `InRelease` lists, a `.deb` whose SHA-256 is the one its index lists, each downloaded
//!   beside the tree ([`PARTIAL`]) and moved into it only once checked; `InRelease` itself
//!   is vouched for by apt's signature check, which the update right after it runs on the
//!   tree's source alone, failing on any error ([`UPDATE`]);
//! - it proves, from apt's own record (the install's `Get:` and `Ign:` lines), that each
//!   package of the closure came from the tree: when the tree's file of a package is
//!   missing or misnamed, apt says `Ign:` and fetches the same version from another
//!   source, silently (seen on 2026-12-09, run 48251439332 of a probe branch, with names
//!   saved percent-encoded); the next outage would then fail the job.
//!
//! The `.deb` files are fetched from the live archive first, then from the snapshot: their
//! bytes are checked against the snapshot's index either way, and the live archive serves a
//! version the updates pocket still holds while the snapshot is down. The indexes come from
//! the snapshot only, signed. So an empty cache needs the snapshot to answer for its two
//! indexes, and for each `.deb` whose version the live archive no longer holds: on
//! 2026-12-09 (run 48296877980), the live archive answered 404 for every `.deb` of the copy.
//!
//! Limits:
//! - from GitHub's cache documentation (not observed): a cache unused for 7 days is evicted,
//!   and one saved by a pull request's run is visible to that pull request only;
//! - the key holds the runner's image, which GitHub renews about weekly (estimate, to
//!   check): the first run on a new image restores the copy of an earlier image
//!   (`restore-keys`) and fetches only what it lacks, which needs the snapshot only for
//!   files no earlier copy holds; with no copy at all (evicted, or never saved), a fill
//!   needs the snapshot for every file, so an outage of the snapshot that falls then still
//!   fails every job until the snapshot answers again.

use crate::{
    runner::Runner,
    steps::{Cmd, Dir, Failure, safe_message},
};

/// The snapshot of Ubuntu's archive the packages come from.
///
/// A timestamp of <https://snapshot.ubuntu.com>. Moving it to a later instant is how a pinned package moves
/// to a newer version; the workflow's cache key holds it, so that a new snapshot never
/// reuses the old tree.
pub const SNAPSHOT: &str = "20261115T000000Z";

/// The packages every job of the check's matrix installs, each at an exact version.
///
/// They come from [`TREE`]: `pulseaudio`, the audio server through which Firefox plays live on a runner
/// with no sound card (`AUDIO_SINK`), and `mesa-vulkan-drivers`, whose lavapipe is the
/// software GPU the tests of the workspaces apart render on (`SOFTWARE_GPU`).
pub const SNAPSHOT_PACKAGES: [(&str, &str); 2] = [
    ("pulseaudio", "1:16.1+dfsg1-2ubuntu10.1"),
    ("mesa-vulkan-drivers", "25.2.8-0ubuntu0.24.04.4"),
];

/// [`SNAPSHOT_PACKAGES`] as apt's install takes them, `<package>=<version>`.
#[must_use]
pub fn asked_packages() -> Vec<String> {
    SNAPSHOT_PACKAGES
        .iter()
        .map(|(package, version)| format!("{package}={version}"))
        .collect()
}

/// Where the copy of the snapshot lives on the runner, the path the workflow caches.
pub const TREE: &str = "/var/cache/poyetik-apt";

/// Where a download waits until it is checked.
///
/// Beside [`TREE`], on its file system, so that
/// the move into the tree is one rename, and outside it, so that the cache never holds a
/// file this command did not vouch for.
pub const PARTIAL: &str = "/var/cache/poyetik-apt.partial";

/// The file of apt's sources that names [`TREE`] alone ([`source_line`]).
pub const SOURCE_FILE: &str = "/etc/apt/sources.list.d/snapshot.list";

/// apt's update of [`TREE`]'s source alone.
///
/// With `--error-on=any` (apt 2.1 or later: the
/// runner's image holds 2.7) so that a bad signature or a missing index fails it instead of
/// a warning. It reads [`SOURCE_FILE`] and no other (`Dir::Etc::sourcelist`, and no
/// `sourceparts` directory) and keeps the lists of the image's sources
/// (`APT::Get::List-Cleanup=0`), which Playwright's `--with-deps` updated before: no
/// outage of the image's archive can fail it, and the install still resolves the closure's
/// packages the updates pocket does not hold from those lists.
pub const UPDATE: [&str; 9] = [
    "apt-get",
    "update",
    "--error-on=any",
    "-o",
    "Dir::Etc::sourcelist=/etc/apt/sources.list.d/snapshot.list",
    "-o",
    "Dir::Etc::sourceparts=-",
    "-o",
    "APT::Get::List-Cleanup=0",
];

/// The suite of the snapshot the packages come from: the release's updates pocket, which
/// keeps only the newest version of each package, hence the snapshot.
const SUITE: &str = "noble-updates";

/// The components of [`SUITE`] the packages and their closure come from.
const COMPONENTS: [&str; 2] = ["main", "universe"];

/// Each component's index, below `dists/<suite>/<component>/`.
const INDEX: &str = "binary-amd64/Packages.xz";

/// The live archive, from which a `.deb` is fetched first: the pool paths are the
/// snapshot's.
const LIVE_ARCHIVE: &str = "http://archive.ubuntu.com/ubuntu";

/// The preference that makes apt take every package it can from [`TREE`].
///
/// A local source, which `apt_preferences(5)` matches by an empty origin, over every other source, and
/// downgrade to it (a priority above 1000): the closure then comes from the snapshot, as
/// the exact versions need.
pub const PREFERENCE: &str = "Package: *\\nPin: origin \"\"\\nPin-Priority: 1001\\n";

/// The snapshot's address.
#[must_use]
pub fn snapshot_url() -> String {
    format!("https://snapshot.ubuntu.com/ubuntu/{SNAPSHOT}")
}

/// The line of apt's sources that names [`TREE`].
///
/// - `signed-by` names Ubuntu's archive key, which the runner's `ubuntu-keyring` holds: apt
///   checks the copied `InRelease` with it, as it checks the snapshot's online;
/// - `target=Packages` asks the source for its package indexes only: the runner's
///   configuration otherwise asks every source for the command-not-found and translation
///   indexes too, which the tree does not hold, and the update fails (probe runs
///   48246189105 and 48251247594, 2026-12-09).
#[must_use]
pub fn source_line() -> String {
    format!(
        "deb [arch=amd64 target=Packages signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] \
         file:{TREE} {SUITE} {}",
        COMPONENTS.join(" ")
    )
}

/// The path of the snapshot's `InRelease` in the tree.
fn release_path() -> String {
    format!("{TREE}/dists/{SUITE}/InRelease")
}

/// The path of a component's index below the tree or the snapshot's address.
fn index_below(base: &str, component: &str) -> String {
    format!("{base}/dists/{SUITE}/{component}/{INDEX}")
}

/// `hash` when it is a SHA-256 in lowercase hexadecimal, as apt's files write it.
///
/// # Errors
///
/// Returns why it is not.
pub(crate) fn sha256_of(hash: &str) -> Result<&str, String> {
    if hash.len() == 64
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(hash)
    } else {
        Err(format!("a malformed SHA-256 \"{}\"", safe_message(hash)))
    }
}

/// The SHA-256 `InRelease` lists for a component's index: a line ` <hash> <size> <path>` of
/// its `SHA256:` field.
///
/// # Errors
///
/// Returns why there is none: the field or the line is missing, or the hash is malformed.
pub(crate) fn listed_index_hash(release: &str, component: &str) -> Result<String, String> {
    let name = format!("{component}/{INDEX}");
    let mut in_field = false;
    for line in release.lines() {
        if !line.starts_with(' ') {
            in_field = line == "SHA256:";
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if in_field
            && let [hash, _size, path] = fields.as_slice()
            && *path == name
        {
            return sha256_of(hash)
                .map(str::to_owned)
                .map_err(|error| format!("{}: {error} for {name}", release_path()));
        }
    }
    Err(format!("{}: lists no SHA-256 for {name}", release_path()))
}

/// A file of the closure `apt-get install --print-uris` gives from the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// Its path below the tree, percent-decoded: the `Filename` of its index.
    pub(crate) path: String,
    /// Its size in bytes.
    pub(crate) size: u64,
}

/// `text` with apt's percent-encoding decoded: apt writes the `+` and `:` of a URI's path as
/// `%2b` and `%3a`, and reads a `file:` source at the decoded path.
///
/// # Errors
///
/// Returns why it cannot be decoded: a `%` not followed by two hexadecimal digits, or bytes
/// that are not UTF-8.
pub(crate) fn percent_decoded(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((&byte, tail)) = rest.split_first() {
        if byte == b'%' {
            let pair = tail
                .get(..2)
                .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit));
            let Some(value) = pair
                .and_then(|pair| core::str::from_utf8(pair).ok())
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            else {
                return Err(format!("a malformed escape in \"{}\"", safe_message(text)));
            };
            decoded.push(value);
            rest = tail.get(2..).unwrap_or_default();
        } else {
            decoded.push(byte);
            rest = tail;
        }
    }
    String::from_utf8(decoded)
        .map_err(|_| format!("\"{}\" is not UTF-8 once decoded", safe_message(text)))
}

/// The files `apt-get install --print-uris -qq` gives from the tree, in its order.
///
/// Each line reads `'<URI>' <file name> <size> MD5Sum:<hash>`; the files of other sources
/// (the image's archive, for the closure's packages the updates pocket does not hold) are
/// read and passed over.
///
/// # Errors
///
/// Returns the first line of another shape, or one from the tree whose path cannot be
/// decoded.
pub(crate) fn tree_files(uris: &str) -> Result<Vec<Wanted>, String> {
    let prefix = format!("file:{TREE}/");
    let mut wanted = Vec::new();
    for line in uris.lines() {
        let unexpected = || {
            format!(
                "an unexpected line of --print-uris: \"{}\"",
                safe_message(line)
            )
        };
        let Some((uri, rest)) = line
            .strip_prefix('\'')
            .and_then(|line| line.split_once("' "))
        else {
            return Err(unexpected());
        };
        let fields: Vec<&str> = rest.split(' ').collect();
        let [_name, size, md5] = fields.as_slice() else {
            return Err(unexpected());
        };
        let Some(size) = size
            .parse::<u64>()
            .ok()
            .filter(|_| size.bytes().all(|byte| byte.is_ascii_digit()))
        else {
            return Err(unexpected());
        };
        if md5
            .strip_prefix("MD5Sum:")
            .is_none_or(|hash| hash.len() != 32)
        {
            return Err(unexpected());
        }
        if let Some(path) = uri.strip_prefix(&prefix) {
            wanted.push(Wanted {
                path: percent_decoded(path)?,
                size,
            });
        }
    }
    Ok(wanted)
}

/// What an index says of one package: its stanza's fields this command reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Listed {
    /// `Package:`.
    pub(crate) package: String,
    /// `Version:`.
    pub(crate) version: String,
    /// `Filename:`, the path below the archive.
    pub(crate) filename: String,
    /// `Size:`, as written.
    pub(crate) size: String,
    /// `SHA256:`, as written.
    pub(crate) sha256: String,
}

/// The stanzas of an index (`Packages`, decompressed) whose `Filename` is one of `paths`.
#[must_use]
pub(crate) fn listed_files(index: &str, paths: &[&str]) -> Vec<Listed> {
    let mut found = Vec::new();
    for stanza in index.split("\n\n") {
        let mut listed = Listed::default();
        for line in stanza.lines() {
            let Some((key, value)) = line.split_once(": ") else {
                continue;
            };
            let field = match key {
                "Package" => &mut listed.package,
                "Version" => &mut listed.version,
                "Filename" => &mut listed.filename,
                "Size" => &mut listed.size,
                "SHA256" => &mut listed.sha256,
                _ => continue,
            };
            value.clone_into(field);
        }
        if paths.contains(&listed.filename.as_str()) {
            found.push(listed);
        }
    }
    found
}

/// The SHA-256 the indexes list for a wanted file, checked against its size.
///
/// # Errors
///
/// Returns why the file cannot be vouched for: no stanza lists it, or one lists it with no
/// SHA-256, a malformed one, or another size than apt gave.
pub(crate) fn vouched<'listed>(
    wanted: &Wanted,
    listed: &'listed [Listed],
) -> Result<&'listed Listed, String> {
    let Some(entry) = listed.iter().find(|entry| entry.filename == wanted.path) else {
        return Err(format!(
            "{}: the snapshot's indexes list no such file",
            wanted.path
        ));
    };
    let _hash = sha256_of(&entry.sha256)
        .map_err(|error| format!("{}: the index lists {error}", wanted.path))?;
    if entry.size != wanted.size.to_string() {
        return Err(format!(
            "{}: the index lists {} bytes, apt {}",
            wanted.path,
            safe_message(&entry.size),
            wanted.size
        ));
    }
    Ok(entry)
}

/// The problems of an install's output: each package of `closure` (its name and version)
/// that apt did not fetch from the tree, by apt's own `Get:` and `Ign:` lines.
///
/// A line of the tree reads `Get:<n> file:<tree> <suite>/<component> <arch> <package>
/// <arch> <version> [<size>]`; `Ign:` for the same means apt could not read the tree's file
/// and fetched the package elsewhere, at the same version. A line of the tree of another
/// shape is a problem too, never passed over.
#[must_use]
pub(crate) fn source_problems(output: &str, closure: &[(&str, &str)]) -> Vec<String> {
    let tree = format!("file:{TREE}");
    let mut problems = Vec::new();
    let mut from_tree = Vec::new();
    let mut elsewhere: Vec<(String, &str, &str)> = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [kind, uri, rest @ ..] = fields.as_slice() else {
            continue;
        };
        let fetched = kind.starts_with("Get:");
        if !fetched && !kind.starts_with("Ign:") {
            continue;
        }
        let package = match rest {
            [_suite, _arch, package, _also, version, ..] => Some((*package, *version)),
            _ => None,
        };
        if *uri == tree {
            match package {
                Some(named) if fetched => from_tree.push(named),
                Some((package, version)) => {
                    elsewhere.push(("apt ignored the tree's file".to_owned(), package, version));
                }
                None => problems.push(format!(
                    "an unexpected line of the install: \"{}\"",
                    safe_message(line)
                )),
            }
        } else if let Some((package, version)) = package
            && fetched
        {
            elsewhere.push((
                format!("fetched from {}", safe_message(uri)),
                package,
                version,
            ));
        }
    }
    for &(package, version) in closure {
        let how: Vec<&str> = elsewhere
            .iter()
            .filter(|(_, name, at)| *name == package && *at == version)
            .map(|(how, ..)| how.as_str())
            .collect();
        // apt says `Get:` for the tree's file before it reads it: an `Ign:` or a fetch
        // from elsewhere after it undoes it.
        if how.is_empty() && from_tree.contains(&(package, version)) {
            continue;
        }
        problems.push(if how.is_empty() {
            format!("{package} {version}: not fetched from the tree")
        } else {
            format!(
                "{package} {version}: not fetched from the tree ({})",
                how.join(", ")
            )
        });
    }
    problems
}

/// A download of `url` to `partial`, a file of [`PARTIAL`], retried `retries` times on any error
/// (`--retry-all-errors`: curl 7.71 or later, the runner's image holding 8.5) at a fixed
/// delay, so that a host answering 502 for a while is waited for without curl's doubling
/// delays.
fn download(url: &str, retries: &str, partial: &str) -> Cmd {
    Cmd::new(
        "curl",
        &[
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--create-dirs",
            "--retry",
            retries,
            "--retry-delay",
            "5",
            "--retry-all-errors",
            "--connect-timeout",
            "30",
            "--max-time",
            "300",
            "--output",
            partial,
            url,
        ],
        Dir::Root,
    )
}

/// Runs `cmd`, its failure said as `cannot <what>: <why>`.
fn ran(runner: &mut dyn Runner, cmd: &Cmd, what: &str) -> Result<(), String> {
    runner
        .run(cmd)
        .map_err(|error| format!("cannot {what}: {error}"))
}

/// Puts the file `urls` serve at `dest`, trying each in turn: downloaded to [`PARTIAL`], under
/// its expected SHA-256 (`InRelease` for none), then
/// moved to `dest` only when its SHA-256 is `expected` (any, for `None`, a file apt checks
/// right after).
///
/// # Errors
///
/// Returns why no URL gave it, each URL's reason in turn, or why it could not be moved.
fn fetch(
    runner: &mut dyn Runner,
    urls: &[(String, &str)],
    dest: &str,
    expected: Option<&str>,
) -> Result<(), String> {
    let partial = format!("{PARTIAL}/{}", expected.unwrap_or("InRelease"));
    let mut reasons = Vec::new();
    for (url, retries) in urls {
        if let Err(error) = runner.run(&download(url, retries, &partial)) {
            reasons.push(error.to_string());
            continue;
        }
        if let Some(want) = expected {
            let got = runner
                .sha256(&partial)
                .map_err(|error| format!("cannot read {partial}: {error}"))?;
            if got != want {
                reasons.push(format!("{url}: SHA-256 {got}, not the listed {want}"));
                continue;
            }
        }
        let dir = dest.rsplit_once('/').map_or(TREE, |(dir, _)| dir);
        ran(
            runner,
            &Cmd::new("mkdir", &["-p", dir], Dir::Root),
            &format!("create {dir}"),
        )?;
        return ran(
            runner,
            &Cmd::new("mv", &["-f", &partial, dest], Dir::Root),
            &format!("move {partial} to {dest}"),
        );
    }
    Err(format!("cannot fetch {dest}: {}", reasons.join("; ")))
}

/// Whether the tree holds `path` with the SHA-256 `hash`: a file missing, unreadable or
/// different is fetched again.
fn holds(runner: &mut dyn Runner, path: &str, hash: &str) -> bool {
    runner.sha256(path).is_ok_and(|digest| digest == hash)
}

/// The snapshot's `InRelease` and indexes in the tree, each index also at its by-hash path,
/// which apt asks for first (`Acquire-By-Hash: yes`); fetches what is missing, and returns
/// the decompressed indexes.
///
/// # Errors
///
/// Returns why a file cannot be fetched, read or copied, or why `InRelease` lists no hash
/// for an index.
fn indexes(runner: &mut dyn Runner, fetched: &mut usize) -> Result<Vec<String>, String> {
    let release = release_path();
    let snapshot = snapshot_url();
    let text = if let Ok(text) = runner.read(&release) {
        text
    } else {
        fetch(
            runner,
            &[(format!("{snapshot}/dists/{SUITE}/InRelease"), "10")],
            &release,
            None,
        )?;
        *fetched = fetched.saturating_add(1);
        runner
            .read(&release)
            .map_err(|error| format!("cannot read {release}: {error}"))?
    };
    let mut decompressed = Vec::new();
    for component in COMPONENTS {
        let hash = listed_index_hash(&text, component)?;
        let index = index_below(TREE, component);
        if !holds(runner, &index, &hash) {
            fetch(
                runner,
                &[(index_below(&snapshot, component), "10")],
                &index,
                Some(&hash),
            )?;
            *fetched = fetched.saturating_add(1);
        }
        let by_hash = format!("{TREE}/dists/{SUITE}/{component}/binary-amd64/by-hash/SHA256");
        let copy = format!("{by_hash}/{hash}");
        if !holds(runner, &copy, &hash) {
            ran(
                runner,
                &Cmd::new("mkdir", &["-p", &by_hash], Dir::Root),
                &format!("create {by_hash}"),
            )?;
            ran(
                runner,
                &Cmd::new("cp", &[&index, &copy], Dir::Root),
                &format!("copy {index}"),
            )?;
        }
        decompressed.push(
            runner
                .capture(&Cmd::new(
                    "xz",
                    &["--decompress", "--stdout", &index],
                    Dir::Root,
                ))
                .map_err(|error| format!("cannot decompress {index}: {error}"))?,
        );
    }
    Ok(decompressed)
}

/// The arguments of apt's install of [`SNAPSHOT_PACKAGES`], before the packages: no
/// recommended package, and the downgrades [`PREFERENCE`] asks for allowed.
const INSTALL: [&str; 4] = [
    "apt-get",
    "install",
    "--no-install-recommends",
    "--allow-downgrades",
];

/// apt's install of [`SNAPSHOT_PACKAGES`], with `options` before them.
fn install(options: &[&str]) -> Cmd {
    let asked = asked_packages();
    let args: Vec<&str> = INSTALL
        .iter()
        .chain(options)
        .copied()
        .chain(asked.iter().map(String::as_str))
        .collect();
    Cmd::new("sudo", &args, Dir::Root)
}

/// `cargo xtask apt-install`: CI's system packages, from the copy of the snapshot.
///
/// Fills the tree with what it lacks of the snapshot, then installs [`SNAPSHOT_PACKAGES`] from it, and proves that every package of the closure
/// came from it. Returns apt's output of the install, then one line saying how many files
/// came from the tree and how many were fetched.
///
/// Runs, in this order: the indexes (fetched if missing); apt's update with
/// `--error-on=any`, which checks `InRelease`'s signature and each index; the closure
/// apt's `--print-uris` gives, each file of the tree's vouched for by the indexes and
/// fetched if missing; every package asked for in it; the install; the sources of the
/// closure in apt's output.
///
/// # Errors
///
/// Returns why the tree cannot be filled, apt refused it or failed, a package asked for is
/// not taken from the tree, or a package of the closure came from elsewhere (one detail per
/// package).
pub fn apt_install(runner: &mut dyn Runner) -> Result<Vec<String>, Failure> {
    let mut fetched = 0_usize;
    let indexes = indexes(runner, &mut fetched)?;
    ran(
        runner,
        &Cmd::new("sudo", &UPDATE, Dir::Root),
        "update apt's package lists",
    )?;
    let uris = runner
        .capture(&install(&["--print-uris", "-qq"]))
        .map_err(|error| format!("cannot list the closure: {error}"))?;
    let wanted = tree_files(&uris)?;
    let paths: Vec<&str> = wanted.iter().map(|file| file.path.as_str()).collect();
    let listed: Vec<Listed> = indexes
        .iter()
        .flat_map(|index| listed_files(index, &paths))
        .collect();
    let live = LIVE_ARCHIVE.to_owned();
    let snapshot = snapshot_url();
    let mut closure = Vec::new();
    for file in &wanted {
        let entry = vouched(file, &listed)?;
        let dest = format!("{TREE}/{}", file.path);
        if !holds(runner, &dest, &entry.sha256) {
            let sources = [
                (format!("{live}/{}", file.path), "2"),
                (format!("{snapshot}/{}", file.path), "10"),
            ];
            fetch(runner, &sources, &dest, Some(&entry.sha256))?;
            fetched = fetched.saturating_add(1);
        }
        closure.push((entry.package.as_str(), entry.version.as_str()));
    }
    for (package, version) in SNAPSHOT_PACKAGES {
        if !closure.contains(&(package, version)) {
            return Err(Failure::from(format!(
                "{package} {version} is not taken from {TREE}: apt's closure holds it from \
                 another source, or not at all"
            )));
        }
    }
    let output = runner
        .capture(&install(&["--yes"]))
        .map_err(|error| format!("cannot install {}: {error}", asked_packages().join(" ")))?;
    let problems = source_problems(&output, &closure);
    if !problems.is_empty() {
        return Err(Failure {
            summary: format!(
                "{} of {} packages of the closure did not come from {TREE}",
                problems.len(),
                closure.len()
            ),
            details: problems,
            usage: false,
        });
    }
    let mut said: Vec<String> = output.lines().map(str::to_owned).collect();
    said.push(format!(
        "{} packages installed from {TREE} ({fetched} files fetched into it)",
        closure.len()
    ));
    Ok(said)
}

#[cfg(test)]
#[path = "apt_tests.rs"]
mod tests;
