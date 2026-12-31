use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::tempdir;

fn to_toml_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn write_test_config(
    config_path: &Path,
    watch_dir: &Path,
    docs_dir: &Path,
    images_dir: &Path,
    duplicates_dir: &Path,
) {
    let content = format!(
        r#"watch_dirs = ["{watch}"]
ignore_extensions = ["tmp", "part", "crdownload"]
duplicates_dir = "{dups}"

[[rules]]
name = "documents"
destination = "{docs}"
extensions = ["pdf", "txt"]

[[rules]]
name = "images"
destination = "{imgs}"
extensions = ["png", "jpg"]
"#,
        watch = to_toml_path(watch_dir),
        dups = to_toml_path(duplicates_dir),
        docs = to_toml_path(docs_dir),
        imgs = to_toml_path(images_dir),
    );
    fs::write(config_path, content).expect("write rules.toml");
}

fn run_sortify(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sortify"))
        .args(args)
        .output()
        .expect("execute sortify binary")
}

struct TestDirs {
    watch: PathBuf,
    docs: PathBuf,
    images: PathBuf,
    duplicates: PathBuf,
    config: PathBuf,
    journal: PathBuf,
}

fn setup_dirs(root: &Path) -> TestDirs {
    let watch = root.join("watch");
    let docs = root.join("sorted/documents");
    let images = root.join("sorted/images");
    let duplicates = root.join("sorted/duplicates");
    let config = root.join("rules.toml");
    let journal = root.join("sortify-journal.jsonl");

    fs::create_dir_all(&watch).expect("create watch dir");
    write_test_config(&config, &watch, &docs, &images, &duplicates);

    TestDirs {
        watch,
        docs,
        images,
        duplicates,
        config,
        journal,
    }
}

#[test]
fn check_accepts_valid_config() {
    let dir = tempdir().expect("create tempdir");
    let dirs = setup_dirs(dir.path());

    let output = run_sortify(&["check", "--config", dirs.config.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "expected check to succeed, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn check_fails_on_invalid_config() {
    let dir = tempdir().expect("create tempdir");
    let invalid_config = dir.path().join("invalid.toml");
    fs::write(&invalid_config, "watch_dirs = []\n").expect("write invalid config");

    let output = run_sortify(&["check", "--config", invalid_config.to_str().unwrap()]);
    assert!(!output.status.success(), "expected check to fail");
}

#[test]
fn scan_dry_run_does_not_move_files() {
    let dir = tempdir().expect("create tempdir");
    let dirs = setup_dirs(dir.path());

    let pdf = dirs.watch.join("statement.pdf");
    fs::write(&pdf, b"statement bytes").expect("write pdf");

    let output = run_sortify(&[
        "scan",
        "--dry-run",
        "--config",
        dirs.config.to_str().unwrap(),
        "--journal",
        dirs.journal.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "dry-run scan failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(pdf.exists(), "source file must remain during dry-run");
    assert!(
        !dirs.docs.exists(),
        "destination dir must not be created during dry-run"
    );
    assert!(
        !dirs.journal.exists(),
        "journal file must not be created during dry-run"
    );
}

#[test]
fn scan_moves_ignores_temp_and_handles_duplicates() {
    let dir = tempdir().expect("create tempdir");
    let dirs = setup_dirs(dir.path());

    fs::create_dir_all(&dirs.docs).expect("create docs dir");
    let existing_in_docs = dirs.docs.join("existing_report.pdf");
    fs::write(&existing_in_docs, b"duplicate payload").expect("write existing file");

    let invoice = dirs.watch.join("invoice.pdf");
    let temp_download = dirs.watch.join("partial.pdf.crdownload");
    let duplicate_in_watch = dirs.watch.join("dup_report.pdf");

    fs::write(&invoice, b"unique invoice").expect("write invoice");
    fs::write(&temp_download, b"incomplete").expect("write temp download");
    fs::write(&duplicate_in_watch, b"duplicate payload").expect("write duplicate");

    let output = run_sortify(&[
        "scan",
        "--config",
        dirs.config.to_str().unwrap(),
        "--journal",
        dirs.journal.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(!invoice.exists());
    assert_eq!(
        fs::read(dirs.docs.join("invoice.pdf")).expect("read moved invoice"),
        b"unique invoice"
    );

    assert!(
        temp_download.exists(),
        "ignored .crdownload file must stay untouched"
    );

    assert!(!duplicate_in_watch.exists());
    assert_eq!(
        fs::read(dirs.duplicates.join("dup_report.pdf")).expect("read moved duplicate"),
        b"duplicate payload"
    );

    let journal_content = fs::read_to_string(&dirs.journal).expect("read journal");
    let journal_lines: Vec<&str> = journal_content.lines().collect();
    assert_eq!(
        journal_lines.len(),
        2,
        "expected 2 journal entries, got: {journal_content}"
    );
}

#[test]
fn scan_then_undo_restores_moved_files() {
    let dir = tempdir().expect("create tempdir");
    let dirs = setup_dirs(dir.path());

    let doc = dirs.watch.join("contract.pdf");
    let img = dirs.watch.join("photo.png");
    fs::write(&doc, b"contract content").expect("write doc");
    fs::write(&img, b"png image bytes").expect("write img");

    let scan_out = run_sortify(&[
        "scan",
        "--config",
        dirs.config.to_str().unwrap(),
        "--journal",
        dirs.journal.to_str().unwrap(),
    ]);
    assert!(
        scan_out.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&scan_out.stderr)
    );
    assert!(!doc.exists());
    assert!(!img.exists());
    assert!(dirs.docs.join("contract.pdf").exists());
    assert!(dirs.images.join("photo.png").exists());

    let undo_out = run_sortify(&[
        "undo",
        "--count",
        "2",
        "--journal",
        dirs.journal.to_str().unwrap(),
    ]);
    assert!(
        undo_out.status.success(),
        "undo failed: {}",
        String::from_utf8_lossy(&undo_out.stderr)
    );

    assert!(!dirs.docs.join("contract.pdf").exists());
    assert!(!dirs.images.join("photo.png").exists());
    assert_eq!(
        fs::read(&doc).expect("read restored doc"),
        b"contract content"
    );
    assert_eq!(
        fs::read(&img).expect("read restored img"),
        b"png image bytes"
    );

    let journal_content = fs::read_to_string(&dirs.journal).expect("read journal after undo");
    assert!(
        journal_content.trim().is_empty(),
        "journal should be empty after undoing all moves"
    );
}
