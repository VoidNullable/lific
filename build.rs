// LIF-430: release builds embed web/dist/ (src/web_assets.rs), but without a
// build script cargo has no idea the crate depends on those files.
// Rebuild the frontend, run `cargo build --release`, and cargo could declare
// the crate fresh and ship the *previous* bundle embedded in the binary —
// silently. That happened mid-incident during LIF-428 and sent the diagnosis
// down a false path (web/dist held index-DYCyqY48.js while the binary kept
// serving index-C49UV6aq.js).
//
// `rerun-if-changed` on a directory watches it recursively, so any change to
// the built bundle invalidates the crate and forces a re-embed.

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::fs;
use std::hash::Hasher as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// The Windows application manifest. `consoleAllocationPolicy=detached` keeps
/// Windows 11 24H2+ from opening a console window when Explorer starts lific
/// at logon (the background service's Run entry), while a terminal still gets
/// an ordinary attached, waited-for CLI. Older Windows ignores the element.
/// Deliberately minimal: no supportedOS, code page or long-path settings, so
/// nothing else about the binary's runtime behavior changes.
const WINDOWS_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <consoleAllocationPolicy xmlns="http://schemas.microsoft.com/SMI/2024/WindowsSettings">detached</consoleAllocationPolicy>
    </windowsSettings>
  </application>
</assembly>
"#;

fn embed_windows_manifest() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out_dir = std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR for build scripts");
    let path = Path::new(&out_dir).join("lific.exe.manifest");
    std::fs::write(&path, WINDOWS_MANIFEST).expect("write the Windows manifest");
    embed_manifest::embed_manifest_file(&path).expect("embed the Windows manifest");
}

/// Gives the Windows main thread the same 8 MB stack Linux and macOS give it,
/// instead of the 1 MB MSVC default. Startup runs clap's derived builders on
/// that thread, and unoptimized builds keep every builder step in its own
/// stack slot: `Command::augment_subcommands` alone reserves over 400 KB, and
/// it grows with each CLI argument. Debug binaries were one subcommand away
/// from overflowing before `--version` could print.
fn reserve_windows_main_stack() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}

fn main() {
    embed_windows_manifest();
    reserve_windows_main_stack();

    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let source_dist = manifest_dir.join("web/dist");

    // The built bundle: changing it must trigger a re-embed.
    println!("cargo:rerun-if-changed=web/dist");
    // The frontend sources: changing them cannot rebuild the bundle for us
    // (unless `build-web` is on), but it re-runs this script so the staleness
    // check below gets a chance to point out that web/dist no longer matches.
    println!("cargo:rerun-if-changed=web/src");

    let release = matches!(std::env::var("PROFILE").as_deref(), Ok("release" | "dist"));
    let dist = if has_frontend_entry(&source_dist) {
        source_dist
    } else if std::env::var_os("CARGO_FEATURE_BUILD_WEB").is_some() {
        // Opt-in only: this runs `bun install`, which needs the network, so
        // default builds stay hermetic for Nix and other sandboxed builders.
        for input in FRONTEND_BUILD_INPUTS {
            if manifest_dir.join(input).exists() {
                println!("cargo:rerun-if-changed={input}");
            }
        }
        build_frontend(&manifest_dir, &out_dir)
    } else {
        if release {
            panic!(
                "web/dist/index.html is missing or empty; build the frontend first with `devenv tasks run lific:web:build`, or enable the `build-web` feature to build it with Bun during the Cargo build (for example `cargo install --git https://github.com/VoidNullable/lific --locked --features build-web`)"
            );
        }
        source_dist
    };

    println!("cargo:rustc-check-cfg=cfg(embedded_web_ui)");
    if release {
        embed_frontend(&dist, &out_dir);
        println!("cargo:rustc-cfg=embedded_web_ui");
    } else {
        // Development builds read the bundle from here on every request, so a
        // rebuilt frontend shows up without recompiling the server.
        println!("cargo:rustc-env=LIFIC_WEB_DIST={}", dist.display());
    }

    let src = manifest_dir.join("web/src");

    match (newest_mtime(&dist), newest_mtime(&src)) {
        (None, _) => {
            println!(
                "cargo:warning=web/dist is missing or empty; development builds use the frontend dev server (run `devenv tasks run lific:web:build` for an embedded UI)"
            );
        }
        (Some(dist_mtime), Some(src_mtime)) if src_mtime > dist_mtime => {
            println!(
                "cargo:warning=web/src is newer than web/dist; the embedded frontend is stale (run `devenv tasks run lific:web:build`)"
            );
        }
        _ => {}
    }
}

/// Compress every file of the built frontend into `out_dir` and write the
/// table src/web_assets.rs includes, sorted by path for its binary search.
///
/// Text is stored as brotli and as gzip, never plain: browsers only ask for
/// brotli over https and on localhost, so a server on a home network needs
/// both, and the rare client that accepts neither gets the gzip copy unpacked.
fn embed_frontend(dist: &Path, out_dir: &Path) {
    let mut files = Vec::new();
    list_files(dist, "", &mut files).expect("list the built frontend");
    files.sort();

    let store = out_dir.join("web-assets");
    if store.exists() {
        fs::remove_dir_all(&store).expect("reset the compressed frontend");
    }
    fs::create_dir_all(&store).expect("create the compressed frontend directory");

    // The largest script takes most of the time, so give each file its own
    // turn on whichever thread is free.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let mut entries = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(files.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(path) = files.get(index) else {
                            return done;
                        };
                        done.push((index, embed_file(dist, path, &store, index)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("compress the frontend"))
            .collect::<Vec<_>>()
    });
    entries.sort_by_key(|(index, _)| *index);

    let mut table = String::from("&[\n");
    for (_, entry) in entries {
        table.push_str(&entry);
    }
    table.push_str("]\n");
    fs::write(out_dir.join("web_assets.rs"), table).expect("write the frontend table");
}

/// Store one file and return its `EmbeddedAsset` expression.
fn embed_file(dist: &Path, path: &str, store: &Path, index: usize) -> String {
    let content = fs::read(dist.join(path)).expect("read a frontend file");
    let mut hasher = DefaultHasher::new();
    hasher.write(&content);
    let hash = hasher.finish();

    let gzip = gzip(&content);
    let mut entry = format!("EmbeddedAsset {{ path: {path:?}, hash: \"{hash:016x}\", body: ");
    // Pictures and fonts are compressed already; a second pass only costs the
    // browser time.
    if gzip.len() < content.len() / 10 * 9 {
        let brotli = brotli(&content);
        let (br, gz) = (
            store.join(format!("{index}.br")),
            store.join(format!("{index}.gz")),
        );
        fs::write(&br, brotli).expect("store a brotli frontend file");
        fs::write(&gz, gzip).expect("store a gzip frontend file");
        let _ = write!(
            entry,
            "EmbeddedBody::Compressed {{ brotli: include_bytes!({br:?}), gzip: include_bytes!({gz:?}) }}"
        );
    } else {
        let plain = store.join(index.to_string());
        fs::write(&plain, content).expect("store a frontend file");
        let _ = write!(entry, "EmbeddedBody::Plain(include_bytes!({plain:?}))");
    }
    entry.push_str(" },\n");
    entry
}

fn brotli(content: &[u8]) -> Vec<u8> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 24,
        size_hint: content.len(),
        ..Default::default()
    };
    let mut compressed = Vec::new();
    brotli::BrotliCompress(&mut &content[..], &mut compressed, &params)
        .expect("compress to memory");
    compressed
}

fn gzip(content: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(content).expect("compress to memory");
    encoder.finish().expect("compress to memory")
}

/// Every file under `dir` as a `/`-separated path, dotfiles left out.
fn list_files(dir: &Path, prefix: &str, files: &mut Vec<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .expect("frontend file names are UTF-8");
        if name.starts_with('.') {
            continue;
        }
        if entry.path().is_dir() {
            list_files(&entry.path(), &format!("{prefix}{name}/"), files)?;
        } else {
            files.push(format!("{prefix}{name}"));
        }
    }
    Ok(())
}

/// Files outside web/src that change what `bun run build` produces. Only
/// watched when `build-web` builds the bundle, so node_modules and dist never
/// trigger a rerun.
const FRONTEND_BUILD_INPUTS: &[&str] = &[
    "web/index.html",
    "web/package.json",
    "web/bun.lock",
    "web/vite.config.ts",
    "web/svelte.config.js",
    "web/tsconfig.json",
    "web/tsconfig.app.json",
    "web/tsconfig.node.json",
    "web/public",
];

/// Build the frontend under OUT_DIR for the `build-web` feature, used by
/// `cargo install --git`: generated web/dist assets are intentionally not
/// checked in, and the build must not write into the checkout.
fn build_frontend(manifest_dir: &Path, out_dir: &Path) -> PathBuf {
    let build_root = out_dir.join("frontend-build");
    let web_root = build_root.join("web");
    if build_root.exists()
        && let Err(error) = fs::remove_dir_all(&build_root)
    {
        panic!("failed to reset the frontend build directory: {error}");
    }
    if let Err(error) = copy_tree(&manifest_dir.join("web"), &web_root) {
        panic!("failed to stage frontend sources for the release build: {error}");
    }
    if let Err(error) = fs::copy(
        manifest_dir.join("Cargo.toml"),
        build_root.join("Cargo.toml"),
    ) {
        panic!("failed to stage Cargo.toml for the frontend build: {error}");
    }

    run_bun(
        &web_root,
        &["install", "--frozen-lockfile", "--linker=hoisted"],
        "install frontend dependencies",
    );
    run_bun(&web_root, &["run", "build"], "build the frontend");

    let dist = web_root.join("dist");
    if !has_frontend_entry(&dist) {
        panic!("Bun completed without producing web/dist/index.html");
    }
    dist
}

fn run_bun(cwd: &Path, args: &[&str], purpose: &str) {
    match Command::new("bun").args(args).current_dir(cwd).status() {
        Ok(status) if status.success() => {}
        Ok(status) => panic!("Bun failed to {purpose} (exit status {status})"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => panic!(
            "Bun is required to build the embedded frontend from Git; install Bun and retry the Cargo install command ({error})"
        ),
        Err(error) => panic!("failed to run Bun to {purpose}: {error}"),
    }
}

fn copy_tree(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "dist" || name == "node_modules" || name == ".git" {
            continue;
        }
        let from = entry.path();
        let to = destination.join(name);
        if entry.file_type()?.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}

fn has_frontend_entry(dist: &Path) -> bool {
    dist.join("index.html")
        .metadata()
        .is_ok_and(|entry| entry.is_file() && entry.len() > 0)
}

/// Newest file modification time anywhere under `dir`, or `None` if the
/// directory is missing or contains no files.
fn newest_mtime(dir: &Path) -> Option<SystemTime> {
    let mut newest: Option<SystemTime> = None;
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        if entry.file_name() == ".gitkeep" {
            continue;
        }
        let path = entry.path();
        let candidate = if path.is_dir() {
            newest_mtime(&path)
        } else {
            entry.metadata().ok().and_then(|m| m.modified().ok())
        };
        if let Some(t) = candidate
            && newest.is_none_or(|n| t > n)
        {
            newest = Some(t);
        }
    }
    newest
}

#[cfg(test)]
mod tests {
    use super::{copy_tree, embed_frontend, has_frontend_entry, newest_mtime};
    use std::io::Read as _;

    #[test]
    fn frontend_text_is_embedded_as_brotli_and_gzip_and_pictures_as_they_are() {
        let dist = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let script = "export const label = 'issue';\n".repeat(500);
        let mut noise = 1u32;
        let picture: Vec<u8> = std::iter::repeat_with(|| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise.to_le_bytes()[0]
        })
        .take(2000)
        .collect();
        std::fs::create_dir(dist.path().join("assets")).unwrap();
        std::fs::write(dist.path().join("assets/index-1.js"), &script).unwrap();
        std::fs::write(dist.path().join("logo.webp"), &picture).unwrap();
        std::fs::write(dist.path().join(".gitkeep"), "").unwrap();

        embed_frontend(dist.path(), out.path());

        let table = std::fs::read_to_string(out.path().join("web_assets.rs")).unwrap();
        let script_at = table.find("path: \"assets/index-1.js\"").unwrap();
        let picture_at = table.find("path: \"logo.webp\"").unwrap();
        assert!(script_at < picture_at, "sorted by path: {table}");
        assert!(!table.contains(".gitkeep"));
        assert!(table[picture_at..].contains("EmbeddedBody::Plain"));

        let store = out.path().join("web-assets");
        let mut unpacked = String::new();
        brotli::Decompressor::new(std::fs::File::open(store.join("0.br")).unwrap(), 4096)
            .read_to_string(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, script);
        unpacked.clear();
        flate2::read::GzDecoder::new(std::fs::File::open(store.join("0.gz")).unwrap())
            .read_to_string(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, script);
        assert_eq!(std::fs::read(store.join("1")).unwrap(), picture);
    }

    #[test]
    fn staged_frontend_sources_leave_out_build_outputs_and_dependencies() {
        let source = tempfile::tempdir().unwrap();
        let staged = tempfile::tempdir().unwrap();
        for dir in ["src/lib", "dist", "node_modules/vite"] {
            std::fs::create_dir_all(source.path().join(dir)).unwrap();
        }
        std::fs::write(source.path().join("package.json"), "{}").unwrap();
        std::fs::write(source.path().join("src/lib/app.ts"), "export {}").unwrap();
        std::fs::write(source.path().join("dist/index.html"), "stale").unwrap();
        std::fs::write(source.path().join("node_modules/vite/index.js"), "").unwrap();

        let web = staged.path().join("web");
        copy_tree(source.path(), &web).unwrap();

        assert!(web.join("package.json").is_file());
        assert!(web.join("src/lib/app.ts").is_file());
        assert!(!web.join("dist").exists());
        assert!(!web.join("node_modules").exists());
    }

    #[test]
    fn assets_without_an_html_entry_are_not_a_shippable_frontend() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bundle.js"), "console.log('hello')").unwrap();
        assert!(!has_frontend_entry(dir.path()));
        std::fs::write(dir.path().join("index.html"), "").unwrap();
        assert!(!has_frontend_entry(dir.path()));
        std::fs::write(dir.path().join("index.html"), "<!doctype html>").unwrap();
        assert!(has_frontend_entry(dir.path()));
    }

    #[test]
    fn checkout_placeholder_is_not_a_built_frontend() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitkeep"), "").unwrap();
        assert_eq!(newest_mtime(dir.path()), None);

        let bundle = dir.path().join("index.html");
        std::fs::write(&bundle, "fixture frontend").unwrap();
        assert_eq!(
            newest_mtime(dir.path()),
            Some(std::fs::metadata(bundle).unwrap().modified().unwrap())
        );
    }
}
