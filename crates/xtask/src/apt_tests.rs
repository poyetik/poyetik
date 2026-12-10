//! Tests of the system packages of CI, on the real outputs of apt and the real indexes of
//! the snapshot, as a probe branch's runs gave them on 2026-12-09 (runs 48251439332 and
//! 48251982664, ubuntu-24.04 runners).

use super::{
    Listed, PARTIAL, SNAPSHOT_PACKAGES, TREE, Wanted, apt_install, asked_packages, listed_files,
    listed_index_hash, percent_decoded, sha256_of, source_line, source_problems, tree_files,
    vouched,
};
use crate::steps::Failure;
use crate::tests::Fake;

/// The snapshot's `InRelease`, its fields but the `MD5Sum:`, `SHA1:` and `SHA256:` lines of
/// other indexes than the package indexes of `main` and `universe` for amd64.
const IN_RELEASE: &str = include_str!("../tests/fixtures/apt/in-release.txt");

/// The stanzas of the snapshot's indexes for the 16 files of the closure, whole.
const PACKAGES: &str = include_str!("../tests/fixtures/apt/packages.txt");

/// `apt-get install --print-uris -qq` of the packages on the runner's image, with the tree
/// as a source: 16 files from the tree, the rest from the image's sources.
const PRINT_URIS: &str = include_str!("../tests/fixtures/apt/print-uris.txt");

/// The install's `Get:` lines when every file of the tree was there.
const FROM_TREE: &str = include_str!("../tests/fixtures/apt/install-from-tree.txt");

/// The install's `Get:` and `Ign:` lines when four files of the tree were saved under
/// percent-encoded names: apt ignored them, and fetched the same versions from the live
/// archive, silently.
const IGN_FALLBACK: &str = include_str!("../tests/fixtures/apt/install-ign-fallback.txt");

/// The SHA-256 `InRelease` lists for `main`'s index, as the fixture holds it.
const MAIN_INDEX: &str = "dacadafcd277ddc605dd1763129bc4a3fb3ca44540fb3c2aa84031780d2f4c7b";

/// The SHA-256 `InRelease` lists for `universe`'s index, as the fixture holds it.
const UNIVERSE_INDEX: &str = "1d8859a62d8079f464e13720bb6debbce577ea2bb0542a4483ed28e4ed83c3b6";

/// Each `Filename` of [`PACKAGES`] with its `SHA256`, read apart from the code under test.
fn listed_hashes() -> Vec<(String, String)> {
    PACKAGES
        .split("\n\n")
        .map(|stanza| {
            let field = |name: &str| {
                stanza
                    .lines()
                    .find_map(|line| line.strip_prefix(name))
                    .unwrap_or_default()
                    .to_owned()
            };
            (field("Filename: "), field("SHA256: "))
        })
        .collect()
}

/// The commands of the install, as the fake knows them.
const PRINT_URIS_LINE: &str = "sudo apt-get install --no-install-recommends \
    --allow-downgrades --print-uris -qq pulseaudio=1:16.1+dfsg1-2ubuntu10.1 \
    mesa-vulkan-drivers=25.2.8-0ubuntu0.24.04.4";

/// apt's update of the tree's source alone.
const UPDATE_LINE: &str = "sudo apt-get update --error-on=any -o Dir::Etc::sourcelist=/etc/apt/sources.list.d/snapshot.list -o Dir::Etc::sourceparts=- -o APT::Get::List-Cleanup=0";

/// The install itself.
const INSTALL_LINE: &str = "sudo apt-get install --no-install-recommends --allow-downgrades \
    --yes pulseaudio=1:16.1+dfsg1-2ubuntu10.1 mesa-vulkan-drivers=25.2.8-0ubuntu0.24.04.4";

/// The tree's path of `main`'s index.
const MAIN_PATH: &str = "/var/cache/poyetik-apt/dists/noble-updates/main/binary-amd64/Packages.xz";

/// The tree's path of `universe`'s index.
const UNIVERSE_PATH: &str =
    "/var/cache/poyetik-apt/dists/noble-updates/universe/binary-amd64/Packages.xz";

/// A fake on which apt answers as on the probe's runner: both indexes decompress to the
/// fixture's stanzas (all in `main`'s, none in `universe`'s), `--print-uris` and the install
/// say what the probe saw.
fn apt_answers() -> Fake {
    let mut fake = Fake::default();
    for (key, text) in [
        (
            format!("capture xz --decompress --stdout {MAIN_PATH}"),
            PACKAGES,
        ),
        (
            format!("capture xz --decompress --stdout {UNIVERSE_PATH}"),
            "",
        ),
        (format!("capture {PRINT_URIS_LINE}"), PRINT_URIS),
        (format!("capture {INSTALL_LINE}"), FROM_TREE),
    ] {
        assert!(
            fake.files.insert(key, text.to_owned()).is_none(),
            "fresh fake"
        );
    }
    fake
}

/// A fake whose tree holds the whole snapshot copy, as a cache hit restores it.
fn hit() -> Fake {
    let mut fake = apt_answers();
    let by_hash = |component: &str, hash: &str| {
        format!(
            "sha256 /var/cache/poyetik-apt/dists/noble-updates/{component}/binary-amd64/by-hash/SHA256/{hash}"
        )
    };
    let mut files = vec![
        (
            "/var/cache/poyetik-apt/dists/noble-updates/InRelease".to_owned(),
            IN_RELEASE.to_owned(),
        ),
        (format!("sha256 {MAIN_PATH}"), MAIN_INDEX.to_owned()),
        (format!("sha256 {UNIVERSE_PATH}"), UNIVERSE_INDEX.to_owned()),
        (by_hash("main", MAIN_INDEX), MAIN_INDEX.to_owned()),
        (
            by_hash("universe", UNIVERSE_INDEX),
            UNIVERSE_INDEX.to_owned(),
        ),
    ];
    for (path, hash) in listed_hashes() {
        files.push((format!("sha256 {TREE}/{path}"), hash));
    }
    for (key, text) in files {
        assert!(
            fake.files.insert(key, text).is_none(),
            "one answer per file"
        );
    }
    fake
}

/// A fake whose tree is empty, as a cache miss leaves it, and on which every download gives
/// the bytes it is listed with, in its partial file.
fn miss() -> Fake {
    let mut fake = apt_answers();
    for hash in [MAIN_INDEX, UNIVERSE_INDEX]
        .map(str::to_owned)
        .into_iter()
        .chain(listed_hashes().into_iter().map(|(_, hash)| hash))
    {
        let _same = fake.files.insert(format!("sha256 {PARTIAL}/{hash}"), hash);
    }
    // The download of `InRelease`, then its move, leave it in the tree.
    fake.rewrite = Some((
        format!("mv -f {PARTIAL}/InRelease /var/cache/poyetik-apt/dists/noble-updates/InRelease"),
        "/var/cache/poyetik-apt/dists/noble-updates/InRelease".to_owned(),
        IN_RELEASE.to_owned(),
    ));
    fake
}

/// What a successful install says: apt's lines, then the count.
fn said(fetched: usize) -> Vec<String> {
    FROM_TREE
        .lines()
        .map(str::to_owned)
        .chain([format!(
            "16 packages installed from /var/cache/poyetik-apt ({fetched} files fetched into it)"
        )])
        .collect()
}

#[test]
fn installs_from_a_full_tree_without_the_network() {
    let mut fake = hit();
    assert_eq!(apt_install(&mut fake), Ok(said(0)));
    assert_eq!(
        fake.ran
            .iter()
            .filter(|line| line.starts_with("curl ")
                || line.starts_with("mv ")
                || line.starts_with("cp "))
            .collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "a hit fetches, moves and copies nothing"
    );
    assert!(
        fake.ran.contains(&UPDATE_LINE.to_owned()),
        "the update reads the tree's source alone, and fails on any error: {:?}",
        fake.ran
    );
}

#[test]
fn fills_an_empty_tree_then_installs_from_it() {
    let mut fake = miss();
    assert_eq!(
        apt_install(&mut fake),
        Ok(said(19)),
        "InRelease, 2 indexes, 16 files"
    );
    let curls: Vec<&String> = fake
        .ran
        .iter()
        .filter(|line| line.starts_with("curl "))
        .collect();
    assert_eq!(curls.len(), 19, "one download each: {curls:?}");
    let first = curls.first().map(|line| line.as_str()).unwrap_or_default();
    assert_eq!(
        first,
        "curl --fail --silent --show-error --location --create-dirs --retry 10 --retry-delay 5 \
         --retry-all-errors --connect-timeout 30 --max-time 300 --output \
         /var/cache/poyetik-apt.partial/InRelease \
         https://snapshot.ubuntu.com/ubuntu/20261115T000000Z/dists/noble-updates/InRelease",
        "the signed InRelease comes from the snapshot only"
    );
    let libpulse = "pool/main/p/pulseaudio/libpulse0_16.1+dfsg1-2ubuntu10.1_amd64.deb";
    let (_, hash) = listed_hashes()
        .into_iter()
        .find(|(path, _)| path == libpulse)
        .unwrap_or_default();
    for expected in [
        format!(
            "curl --fail --silent --show-error --location --create-dirs --retry 2 --retry-delay 5 \
             --retry-all-errors --connect-timeout 30 --max-time 300 --output \
             /var/cache/poyetik-apt.partial/{hash} http://archive.ubuntu.com/ubuntu/{libpulse}"
        ),
        format!("mv -f /var/cache/poyetik-apt.partial/{hash} /var/cache/poyetik-apt/{libpulse}"),
        format!(
            "cp {MAIN_PATH} /var/cache/poyetik-apt/dists/noble-updates/main/binary-amd64/by-hash/SHA256/{MAIN_INDEX}"
        ),
    ] {
        assert!(fake.ran.contains(&expected), "{expected} in {:?}", fake.ran);
    }
}

/// A tree restored from an earlier image's copy (`restore-keys`) holds most files right, but
/// may hold others with other bytes or not at all: only those are fetched, each moved into the
/// tree once its hash matched, and the right ones are left as they are.
#[test]
fn fetches_only_the_wrong_and_missing_files_of_a_restored_tree() {
    let mut fake = hit();
    let listed = listed_hashes();
    let (wrong, wrong_hash) = listed.first().cloned().unwrap_or_default();
    let (missing, missing_hash) = listed.get(1).cloned().unwrap_or_default();
    let other = "0".repeat(64);
    let _other_bytes = fake
        .files
        .insert(format!("sha256 {TREE}/{wrong}"), other.clone());
    let _gone = fake.files.remove(&format!("sha256 {TREE}/{missing}"));
    let _other_index = fake.files.insert(format!("sha256 {UNIVERSE_PATH}"), other);
    for hash in [&wrong_hash, &missing_hash, &UNIVERSE_INDEX.to_owned()] {
        let _download = fake
            .files
            .insert(format!("sha256 {PARTIAL}/{hash}"), hash.clone());
    }
    assert_eq!(
        apt_install(&mut fake),
        Ok(said(3)),
        "one index and two files fetched"
    );
    // The files come in the order of apt's closure, which this test does not hold.
    let mut moved: Vec<&String> = fake
        .ran
        .iter()
        .filter(|line| line.starts_with("mv "))
        .collect();
    moved.sort();
    let mut expected = [
        format!("mv -f {PARTIAL}/{UNIVERSE_INDEX} {UNIVERSE_PATH}"),
        format!("mv -f {PARTIAL}/{wrong_hash} {TREE}/{wrong}"),
        format!("mv -f {PARTIAL}/{missing_hash} {TREE}/{missing}"),
    ];
    expected.sort();
    assert_eq!(
        moved,
        expected.iter().collect::<Vec<_>>(),
        "each wrong or missing file moved in once its hash matched, and nothing else"
    );
}

#[test]
fn takes_a_file_from_the_snapshot_when_the_live_archive_fails_it() {
    let mut fake = hit();
    let path = "pool/main/m/mesa/mesa-vulkan-drivers_25.2.8-0ubuntu0.24.04.4_amd64.deb";
    let (_, hash) = listed_hashes()
        .into_iter()
        .find(|(listed, _)| listed == path)
        .unwrap_or_default();
    let _gone = fake.files.remove(&format!("sha256 {TREE}/{path}"));
    let live = format!(
        "curl --fail --silent --show-error --location --create-dirs --retry 2 --retry-delay 5 \
         --retry-all-errors --connect-timeout 30 --max-time 300 --output {PARTIAL}/{hash} \
         http://archive.ubuntu.com/ubuntu/{path}"
    );
    let snapshot = format!(
        "curl --fail --silent --show-error --location --create-dirs --retry 10 --retry-delay 5 \
         --retry-all-errors --connect-timeout 30 --max-time 300 --output {PARTIAL}/{hash} \
         https://snapshot.ubuntu.com/ubuntu/20261115T000000Z/{path}"
    );
    // The live archive serves other bytes; the snapshot, the listed ones.
    let _other = fake
        .files
        .insert(format!("sha256 {PARTIAL}/{hash}"), "0".repeat(64));
    fake.rewrite = Some((
        snapshot.clone(),
        format!("sha256 {PARTIAL}/{hash}"),
        hash.clone(),
    ));
    assert_eq!(apt_install(&mut fake), Ok(said(1)));
    let fetches: Vec<&String> = fake
        .ran
        .iter()
        .filter(|line| line.starts_with("curl ") || line.starts_with("mv "))
        .collect();
    assert_eq!(
        fetches,
        [
            &live,
            &snapshot,
            &format!("mv -f {PARTIAL}/{hash} {TREE}/{path}")
        ],
        "the snapshot after the live archive, moved once checked"
    );
}

#[test]
fn writes_nothing_whose_hash_is_not_the_listed_one() {
    let mut fake = hit();
    let path = "pool/main/p/pulseaudio/libpulse0_16.1+dfsg1-2ubuntu10.1_amd64.deb";
    let (_, hash) = listed_hashes()
        .into_iter()
        .find(|(listed, _)| listed == path)
        .unwrap_or_default();
    let _gone = fake.files.remove(&format!("sha256 {TREE}/{path}"));
    let other = "f".repeat(64);
    let _tampered = fake
        .files
        .insert(format!("sha256 {PARTIAL}/{hash}"), other.clone());
    assert_eq!(
        apt_install(&mut fake),
        Err(Failure::from(format!(
            "cannot fetch {TREE}/{path}: http://archive.ubuntu.com/ubuntu/{path}: SHA-256 {other}, \
             not the listed {hash}; https://snapshot.ubuntu.com/ubuntu/20261115T000000Z/{path}: \
             SHA-256 {other}, not the listed {hash}"
        )))
    );
    assert!(
        !fake.ran.iter().any(|line| line.starts_with("mv ")),
        "nothing moved into the tree: {:?}",
        fake.ran
    );
}

#[test]
fn says_why_no_source_gave_a_file() {
    let mut fake = hit();
    let release = format!("{TREE}/dists/noble-updates/InRelease");
    let _gone = fake.files.remove(&release);
    let download = format!(
        "curl --fail --silent --show-error --location --create-dirs --retry 10 --retry-delay 5 \
         --retry-all-errors --connect-timeout 30 --max-time 300 --output {PARTIAL}/InRelease \
         https://snapshot.ubuntu.com/ubuntu/20261115T000000Z/dists/noble-updates/InRelease"
    );
    fake.fail = Some(download.clone());
    assert_eq!(
        apt_install(&mut fake),
        Err(Failure::from(format!(
            "cannot fetch {release}: `{download}` exited with code 3"
        )))
    );
}

#[test]
fn fails_when_apt_refuses_the_tree() {
    let mut fake = hit();
    fake.fail = Some(UPDATE_LINE.to_owned());
    assert_eq!(
        apt_install(&mut fake),
        Err(Failure::from(format!(
            "cannot update apt's package lists: `{UPDATE_LINE}` exited with code 3"
        )))
    );
    assert!(
        !fake.ran.iter().any(|line| line.contains("--print-uris")),
        "nothing installed after a refused update"
    );
}

#[test]
fn refuses_an_install_that_took_packages_of_the_tree_elsewhere() {
    let mut fake = hit();
    let _ign = fake
        .files
        .insert(format!("capture {INSTALL_LINE}"), IGN_FALLBACK.to_owned());
    let failure = apt_install(&mut fake)
        .err()
        .unwrap_or_else(|| Failure::from(String::new()));
    assert_eq!(
        failure.summary,
        "4 of 16 packages of the closure did not come from /var/cache/poyetik-apt"
    );
    let ignored =
        "apt ignored the tree's file, fetched from http://azure.archive.ubuntu.com/ubuntu";
    assert_eq!(
        failure.details,
        [
            format!("libpulse0 1:16.1+dfsg1-2ubuntu10.1: not fetched from the tree ({ignored})"),
            format!("librsvg2-2 2.58.0+dfsg-1ubuntu0.1: not fetched from the tree ({ignored})"),
            format!(
                "pulseaudio-utils 1:16.1+dfsg1-2ubuntu10.1: not fetched from the tree ({ignored})"
            ),
            format!("pulseaudio 1:16.1+dfsg1-2ubuntu10.1: not fetched from the tree ({ignored})"),
        ]
    );
}

#[test]
fn reads_each_source_from_apt_own_lines() {
    let closure = [
        ("libpulse0", "1:16.1+dfsg1-2ubuntu10.1"),
        ("libvpx9", "1.14.0-1ubuntu2.3"),
    ];
    assert_eq!(
        source_problems(FROM_TREE, &closure),
        Vec::<String>::new(),
        "the tree's"
    );
    let elsewhere = "Get:3 http://archive.ubuntu.com/ubuntu noble-updates/main amd64 libpulse0 \
                     amd64 1:16.1+dfsg1-2ubuntu10.1 [292 kB]\n";
    assert_eq!(
        source_problems(elsewhere, &closure),
        [
            "libpulse0 1:16.1+dfsg1-2ubuntu10.1: not fetched from the tree (fetched from \
             http://archive.ubuntu.com/ubuntu)",
            "libvpx9 1.14.0-1ubuntu2.3: not fetched from the tree",
        ],
        "fetched elsewhere, or not at all"
    );
    // Another version from the tree is not the one of the closure.
    let other = "Get:3 file:/var/cache/poyetik-apt noble-updates/main amd64 libpulse0 amd64 \
                 1:16.1+dfsg1-2ubuntu10.2 [292 kB]\n";
    assert_eq!(
        source_problems(other, &closure[..1]),
        ["libpulse0 1:16.1+dfsg1-2ubuntu10.1: not fetched from the tree"]
    );
    let short = "Get:3 file:/var/cache/poyetik-apt noble-updates/main amd64 libpulse0\n";
    assert_eq!(
        source_problems(short, &[]),
        [format!(
            "an unexpected line of the install: \"{}\"",
            short.trim_end()
        )],
        "a line of the tree of another shape"
    );
    // Lines of other kinds, and the mirror list of another file: source, are passed over.
    let others =
        "Reading package lists...\nGet:17 file:/etc/apt/apt-mirrors.txt Mirrorlist [152 B]\n";
    assert_eq!(source_problems(others, &[]), Vec::<String>::new());
}

#[test]
fn reads_the_index_hashes_of_the_signed_release() {
    assert_eq!(
        listed_index_hash(IN_RELEASE, "main"),
        Ok(MAIN_INDEX.to_owned())
    );
    assert_eq!(
        listed_index_hash(IN_RELEASE, "universe"),
        Ok(UNIVERSE_INDEX.to_owned())
    );
    // Only the SHA256 field counts: its MD5Sum and SHA1 lines name the same files.
    let sha1_only: String = IN_RELEASE
        .split_once("SHA256:")
        .map(|(before, _)| before.to_owned())
        .unwrap_or_default();
    assert_eq!(
        listed_index_hash(&sha1_only, "main"),
        Err(format!(
            "{TREE}/dists/noble-updates/InRelease: lists no SHA-256 for main/binary-amd64/Packages.xz"
        ))
    );
    let malformed = IN_RELEASE.replace(MAIN_INDEX, &MAIN_INDEX.to_uppercase());
    assert_eq!(
        listed_index_hash(&malformed, "main"),
        Err(format!(
            "{TREE}/dists/noble-updates/InRelease: a malformed SHA-256 \"{}\" for \
             main/binary-amd64/Packages.xz",
            MAIN_INDEX.to_uppercase()
        ))
    );
    let extra = IN_RELEASE.replace(
        "main/binary-amd64/Packages.xz\n",
        "main/binary-amd64/Packages.xz extra\n",
    );
    assert_ne!(extra, IN_RELEASE, "the line is in the fixture");
    assert_eq!(
        listed_index_hash(&extra, "main"),
        Err(format!(
            "{TREE}/dists/noble-updates/InRelease: lists no SHA-256 for main/binary-amd64/Packages.xz"
        )),
        "a line of four fields is not read"
    );
}

#[test]
fn accepts_only_a_lowercase_hexadecimal_sha256() {
    assert_eq!(sha256_of(MAIN_INDEX), Ok(MAIN_INDEX));
    let short = MAIN_INDEX.get(1..).unwrap_or_default();
    for wrong in [
        short,
        &format!("{MAIN_INDEX}0"),
        &MAIN_INDEX.to_uppercase(),
        &format!("g{short}"),
        "",
    ] {
        assert_eq!(
            sha256_of(wrong),
            Err(format!("a malformed SHA-256 \"{wrong}\"")),
            "{wrong}"
        );
    }
}

#[test]
fn decodes_the_paths_apt_encodes() {
    for (encoded, decoded) in [
        (
            "libpulse0_16.1%2bdfsg1-2ubuntu10.1_amd64.deb",
            "libpulse0_16.1+dfsg1-2ubuntu10.1_amd64.deb",
        ),
        ("a%3Ab%7ec", "a:b~c"),
        ("plain", "plain"),
        ("", ""),
    ] {
        assert_eq!(
            percent_decoded(encoded),
            Ok(decoded.to_owned()),
            "{encoded}"
        );
    }
    for malformed in ["a%2", "a%", "a%zz", "a%+1", "a%-1"] {
        assert_eq!(
            percent_decoded(malformed),
            Err(format!("a malformed escape in \"{malformed}\"")),
            "{malformed}"
        );
    }
    assert_eq!(
        percent_decoded("a%ff"),
        Err("\"a%ff\" is not UTF-8 once decoded".to_owned())
    );
}

#[test]
fn lists_the_tree_files_of_apt_closure() {
    let wanted = tree_files(PRINT_URIS).unwrap_or_default();
    assert_eq!(wanted.len(), 16, "the probe's closure from the tree");
    assert_eq!(
        wanted.get(2),
        Some(&Wanted {
            path: "pool/main/p/pulseaudio/libpulse0_16.1+dfsg1-2ubuntu10.1_amd64.deb".to_owned(),
            size: 292_098,
        }),
        "decoded"
    );
    let tree_line =
        "'file:/var/cache/poyetik-apt/pool/a.deb' a.deb 12 MD5Sum:e3c035edc1b80991606f663892d730c8";
    for malformed in [
        "file:/var/cache/poyetik-apt/pool/a.deb a.deb 12 MD5Sum:e3c035edc1b80991606f663892d730c8",
        "'file:/var/cache/poyetik-apt/pool/a.deb' a.deb 12",
        "'file:/var/cache/poyetik-apt/pool/a.deb' a.deb +12 MD5Sum:e3c035edc1b80991606f663892d730c8",
        "'file:/var/cache/poyetik-apt/pool/a.deb' a.deb 12 SHA256:e3c035edc1b80991606f663892d730c8",
        "'file:/var/cache/poyetik-apt/pool/a.deb' a.deb 12 MD5Sum:e3c0",
        "'file:/var/cache/poyetik-apt/pool/a.deb' a.deb 12 MD5Sum:e3c035edc1b80991606f663892d730c8 x",
        "",
    ] {
        assert_eq!(
            tree_files(&format!("{tree_line}\n{malformed}\n")),
            Err(format!(
                "an unexpected line of --print-uris: \"{malformed}\""
            )),
            "{malformed}"
        );
    }
    assert_eq!(
        tree_files(
            "'file:/var/cache/poyetik-apt/a%2.deb' a.deb 12 MD5Sum:e3c035edc1b80991606f663892d730c8\n"
        ),
        Err("a malformed escape in \"a%2.deb\"".to_owned())
    );
}

#[test]
fn vouches_for_a_file_by_its_listed_hash_and_size() {
    let wanted = tree_files(PRINT_URIS).unwrap_or_default();
    let paths: Vec<&str> = wanted.iter().map(|file| file.path.as_str()).collect();
    let listed = listed_files(PACKAGES, &paths);
    assert_eq!(listed.len(), 16, "every file of the closure is listed");
    let first = wanted.first().cloned().unwrap_or(Wanted {
        path: String::new(),
        size: 0,
    });
    let entry = vouched(&first, &listed).cloned().unwrap_or_default();
    assert_eq!(
        (
            entry.package.as_str(),
            entry.version.as_str(),
            entry.size.as_str()
        ),
        ("liborc-0.4-0t64", "1:0.4.38-1ubuntu0.1", "207380")
    );
    let unlisted = Wanted {
        path: "pool/x.deb".to_owned(),
        size: 1,
    };
    assert_eq!(
        vouched(&unlisted, &listed),
        Err("pool/x.deb: the snapshot's indexes list no such file".to_owned())
    );
    let resized = Wanted {
        size: 207_381,
        ..first.clone()
    };
    assert_eq!(
        vouched(&resized, &listed),
        Err(format!(
            "{}: the index lists 207380 bytes, apt 207381",
            first.path
        ))
    );
    for (sha256, said) in [(String::new(), "\"\""), ("ab".to_owned(), "\"ab\"")] {
        let broken = [Listed {
            sha256,
            ..entry.clone()
        }];
        assert_eq!(
            vouched(&first, &broken),
            Err(format!(
                "{}: the index lists a malformed SHA-256 {said}",
                first.path
            ))
        );
    }
}

#[test]
fn refuses_a_closure_that_takes_an_asked_package_elsewhere() {
    let mut fake = hit();
    let without_pulseaudio: String = PRINT_URIS
        .lines()
        .filter(|line| !line.contains("/pulseaudio_"))
        .flat_map(|line| [line, "\n"])
        .collect();
    let _fewer = fake
        .files
        .insert(format!("capture {PRINT_URIS_LINE}"), without_pulseaudio);
    assert_eq!(
        apt_install(&mut fake),
        Err(Failure::from(
            "pulseaudio 1:16.1+dfsg1-2ubuntu10.1 is not taken from /var/cache/poyetik-apt: apt's \
             closure holds it from another source, or not at all"
                .to_owned()
        ))
    );
}

#[test]
fn names_the_tree_and_the_packages_as_the_workflow_writes_them() {
    assert_eq!(
        source_line(),
        "deb [arch=amd64 target=Packages signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] \
         file:/var/cache/poyetik-apt noble-updates main universe"
    );
    assert_eq!(
        asked_packages(),
        [
            "pulseaudio=1:16.1+dfsg1-2ubuntu10.1",
            "mesa-vulkan-drivers=25.2.8-0ubuntu0.24.04.4"
        ]
    );
    assert_eq!(SNAPSHOT_PACKAGES.len(), 2);
    assert!(
        super::UPDATE.contains(&format!("Dir::Etc::sourcelist={}", super::SOURCE_FILE).as_str()),
        "the update reads the file the workflow writes the source to"
    );
}

/// What `cargo xtask` with `args` exits with, and writes on stdout and stderr, on `fake`.
fn cli(args: &[&str], fake: &mut Fake) -> (u8, String, String) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::tests::run_cli(&args, fake, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap_or_default(),
        String::from_utf8(err).unwrap_or_default(),
    )
}

#[test]
fn cli_installs_or_says_each_package_that_came_from_elsewhere() {
    let mut text = said(0).join("\n");
    text.push('\n');
    assert_eq!(cli(&["apt-install"], &mut hit()), (0, text, String::new()));
    let mut fake = hit();
    let _ign = fake
        .files
        .insert(format!("capture {INSTALL_LINE}"), IGN_FALLBACK.to_owned());
    let (code, out, err) = cli(&["apt-install"], &mut fake);
    assert_eq!(
        (code, out.lines().count(), err),
        (
            1,
            4,
            "error: 4 of 16 packages of the closure did not come from /var/cache/poyetik-apt\n"
                .to_owned()
        ),
        "one line per package on stdout: {out}"
    );
    assert_eq!(
        cli(&["apt-install", "now"], &mut hit()),
        (
            2,
            String::new(),
            "error: `apt-install` takes no argument (see: cargo xtask help)\n".to_owned()
        )
    );
}

#[test]
fn says_each_command_of_the_install_that_failed_and_installs_nothing_after_it() {
    let xz = format!("xz --decompress --stdout {MAIN_PATH}");
    for (line, said) in [
        (
            xz.clone(),
            format!("cannot decompress {MAIN_PATH}: `{xz}` exited with code 3"),
        ),
        (
            PRINT_URIS_LINE.to_owned(),
            format!("cannot list the closure: `{PRINT_URIS_LINE}` exited with code 3"),
        ),
        (
            INSTALL_LINE.to_owned(),
            format!(
                "cannot install pulseaudio=1:16.1+dfsg1-2ubuntu10.1 \
                 mesa-vulkan-drivers=25.2.8-0ubuntu0.24.04.4: `{INSTALL_LINE}` exited with code 3"
            ),
        ),
    ] {
        let mut fake = hit();
        fake.fail = Some(line.clone());
        assert_eq!(apt_install(&mut fake), Err(Failure::from(said)), "{line}");
        let at = fake
            .ran
            .iter()
            .position(|ran| ran.ends_with(line.as_str()))
            .expect("the failed command ran");
        assert_eq!(
            fake.ran.get(at.saturating_add(1)..),
            Some(&[][..]),
            "{line}: nothing ran after it"
        );
    }
}

#[test]
fn says_why_a_fetched_file_cannot_be_read() {
    // A downloaded index whose partial file cannot be hashed.
    let mut fake = miss();
    let partial = format!("{PARTIAL}/{MAIN_INDEX}");
    fake.broken = Some(format!("sha256 {partial}"));
    assert_eq!(
        apt_install(&mut fake),
        Err(Failure::from(format!("cannot read {partial}: unreadable")))
    );
    // `InRelease` fetched, then not found where its move left it.
    let mut unmoved = miss();
    unmoved.rewrite = None;
    assert_eq!(
        apt_install(&mut unmoved),
        Err(Failure::from(
            "cannot read /var/cache/poyetik-apt/dists/noble-updates/InRelease: missing".to_owned()
        ))
    );
}

#[test]
fn passes_over_the_lines_that_name_no_source_of_a_package() {
    // A continuation line of a stanza, apt's lines of fewer than two words, and a file another
    // source ignored.
    let stanza = PACKAGES.split("\n\n").next().expect("a stanza").to_owned();
    let path = stanza
        .lines()
        .find_map(|line| line.strip_prefix("Filename: "))
        .expect("its file")
        .to_owned();
    let continued = format!("{stanza}\n a continuation line without a field");
    assert_eq!(
        listed_files(&continued, &[path.as_str()]),
        listed_files(&stanza, &[path.as_str()])
    );
    assert_eq!(listed_files(&stanza, &[path.as_str()]).len(), 1);
    let closure = [("libpulse0", "1:16.1+dfsg1-2ubuntu10.1")];
    assert_eq!(
        source_problems(&format!("\nDone\n{FROM_TREE}"), &closure),
        Vec::<String>::new()
    );
    // A file another source ignored was taken from nowhere: only a fetch from elsewhere counts.
    let ignored_elsewhere = "Ign:3 http://archive.ubuntu.com/ubuntu noble-updates/main amd64 \
                             libpulse0 amd64 1:16.1+dfsg1-2ubuntu10.1\n";
    assert_eq!(
        source_problems(&format!("{ignored_elsewhere}{FROM_TREE}"), &closure),
        Vec::<String>::new()
    );
    let fetched_elsewhere = ignored_elsewhere.replace("Ign:3", "Get:3");
    assert_eq!(
        source_problems(&format!("{fetched_elsewhere}{FROM_TREE}"), &closure),
        vec![
            "libpulse0 1:16.1+dfsg1-2ubuntu10.1: not fetched from the tree (fetched from \
             http://archive.ubuntu.com/ubuntu)"
                .to_owned()
        ],
        "the control: the same line as a fetch is refused"
    );
}
