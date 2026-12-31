//! Computing file digests and detecting duplicate files.

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use crate::error::Result;

/// Fixed 64 KiB buffer size for streaming file hashing.
#[allow(dead_code)]
const BUFFER_SIZE: usize = 64 * 1024;

/// Computes the lowercase hexadecimal BLAKE3 digest of a stream in fixed-size chunks.
#[allow(dead_code)]
pub fn hash_reader(reader: &mut impl Read) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0u8; BUFFER_SIZE];

    loop {
        let bytes_read = reader.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }

    Ok(hasher.finalize().to_hex().to_string())
}

/// Computes the lowercase hexadecimal BLAKE3 digest of the file at `path`.
#[allow(dead_code)]
pub fn hash_file(path: impl AsRef<Path>) -> Result<String> {
    let mut file = File::open(path.as_ref())?;
    hash_reader(&mut file)
}

/// Returns `true` if the two files have identical sizes and identical BLAKE3 digests.
#[allow(dead_code)]
pub fn are_files_identical(path_a: impl AsRef<Path>, path_b: impl AsRef<Path>) -> Result<bool> {
    let path_a = path_a.as_ref();
    let path_b = path_b.as_ref();

    let len_a = fs::metadata(path_a)?.len();
    let len_b = fs::metadata(path_b)?.len();

    if len_a != len_b {
        return Ok(false);
    }

    Ok(hash_file(path_a)? == hash_file(path_b)?)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;

    use tempfile::tempdir;

    use super::{are_files_identical, hash_file, hash_reader};
    use crate::error::SortifyError;

    #[test]
    fn identical_content_produces_identical_hash() {
        let dir = tempdir().expect("create tempdir");
        let file_a = dir.path().join("alpha.txt");
        let file_b = dir.path().join("beta.bin");

        fs::write(&file_a, b"sortify duplicate check").expect("write file_a");
        fs::write(&file_b, b"sortify duplicate check").expect("write file_b");

        let hash_a = hash_file(&file_a).expect("hash file_a");
        let hash_b = hash_file(&file_b).expect("hash file_b");

        assert_eq!(hash_a, hash_b);
        assert_eq!(hash_a.len(), 64);
    }

    #[test]
    fn different_content_produces_different_hashes() {
        let dir = tempdir().expect("create tempdir");
        let file_a = dir.path().join("one.txt");
        let file_b = dir.path().join("two.txt");

        fs::write(&file_a, b"content one").expect("write file_a");
        fs::write(&file_b, b"content two").expect("write file_b");

        let hash_a = hash_file(&file_a).expect("hash file_a");
        let hash_b = hash_file(&file_b).expect("hash file_b");

        assert_ne!(hash_a, hash_b);
    }

    #[test]
    fn empty_file_produces_valid_64_char_hex_hash() {
        let dir = tempdir().expect("create tempdir");
        let empty = dir.path().join("empty.dat");
        fs::write(&empty, b"").expect("write empty file");

        let digest = hash_file(&empty).expect("hash empty file");
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(digest, blake3::hash(b"").to_hex().as_str());
    }

    #[test]
    fn hash_reader_streams_data_larger_than_buffer() {
        let data: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        let mut cursor = Cursor::new(&data);

        let streamed = hash_reader(&mut cursor).expect("stream hash");
        let expected = blake3::hash(&data).to_hex().to_string();

        assert_eq!(streamed, expected);
    }

    #[test]
    fn are_files_identical_handles_all_cases() {
        let dir = tempdir().expect("create tempdir");
        let a = dir.path().join("a.bin");
        let a_copy = dir.path().join("a_copy.bin");
        let same_size_diff = dir.path().join("same_size_diff.bin");
        let diff_size = dir.path().join("diff_size.bin");

        fs::write(&a, b"12345678").expect("write a");
        fs::write(&a_copy, b"12345678").expect("write a_copy");
        fs::write(&same_size_diff, b"87654321").expect("write same_size_diff");
        fs::write(&diff_size, b"1234").expect("write diff_size");

        assert!(are_files_identical(&a, &a_copy).expect("identical check"));
        assert!(!are_files_identical(&a, &same_size_diff).expect("same size diff check"));
        assert!(!are_files_identical(&a, &diff_size).expect("diff size check"));
    }

    #[test]
    fn hash_file_returns_io_error_for_missing_file() {
        let dir = tempdir().expect("create tempdir");
        let missing = dir.path().join("does_not_exist.txt");

        let err = hash_file(&missing).expect_err("missing file should fail");
        assert!(
            matches!(err, SortifyError::Io(_)),
            "expected SortifyError::Io, got {err:?}"
        );
    }
}
