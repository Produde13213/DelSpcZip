//! Hash/checksum computation for files and archives.

use std::path::{Path, PathBuf};
use std::io::{BufReader, Read};
use std::fs::File;
use anyhow::Result;
use blake3;
use md5;
use sha2::{Sha256, Sha512, Digest};
use crc32fast;

/// Supported hash algorithms
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlgorithm {
    CRC32,
    MD5,
    SHA256,
    SHA512,
    BLAKE3,
    XXH3, // Using BLAKE3 as placeholder since xxhash isn't in deps yet
}

impl HashAlgorithm {
    pub fn all() -> &'static [HashAlgorithm] {
        &[
            HashAlgorithm::CRC32,
            HashAlgorithm::MD5,
            HashAlgorithm::SHA256,
            HashAlgorithm::SHA512,
            HashAlgorithm::BLAKE3,
            HashAlgorithm::XXH3,
        ]
    }
    
    pub fn label(&self) -> &'static str {
        match self {
            HashAlgorithm::CRC32 => "CRC32",
            HashAlgorithm::MD5 => "MD5",
            HashAlgorithm::SHA256 => "SHA-256",
            HashAlgorithm::SHA512 => "SHA-512",
            HashAlgorithm::BLAKE3 => "BLAKE3",
            HashAlgorithm::XXH3 => "XXH3 (via BLAKE3)",
        }
    }
    
    pub fn extension(&self) -> &'static str {
        match self {
            HashAlgorithm::CRC32 => ".crc32",
            HashAlgorithm::MD5 => ".md5",
            HashAlgorithm::SHA256 => ".sha256",
            HashAlgorithm::SHA512 => ".sha512",
            HashAlgorithm::BLAKE3 => ".blake3",
            HashAlgorithm::XXH3 => ".xxh3",
        }
    }
    
    pub fn hash_length(&self) -> usize {
        match self {
            HashAlgorithm::CRC32 => 8, // 4 bytes = 8 hex chars
            HashAlgorithm::MD5 => 32,
            HashAlgorithm::SHA256 => 64,
            HashAlgorithm::SHA512 => 128,
            HashAlgorithm::BLAKE3 => 64,
            HashAlgorithm::XXH3 => 64,
        }
    }
}

/// Compute hash of a file
pub fn hash_file(path: &Path, algorithm: HashAlgorithm) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut buffer = vec![0u8; 8192];
    
    match algorithm {
        HashAlgorithm::CRC32 => {
            let mut hasher = crc32fast::Hasher::new();
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
            }
            Ok(format!("{:08x}", hasher.finalize()))
        }
        HashAlgorithm::MD5 => {
            let mut hasher = md5::Md5::new();
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
            }
            Ok(format!("{:x}", hasher.finalize()))
        }
        HashAlgorithm::SHA256 => {
            let mut hasher = Sha256::new();
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
            }
            Ok(format!("{:x}", hasher.finalize()))
        }
        HashAlgorithm::SHA512 => {
            let mut hasher = Sha512::new();
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
            }
            Ok(format!("{:x}", hasher.finalize()))
        }
        HashAlgorithm::BLAKE3 => {
            let mut hasher = blake3::Hasher::new();
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
            }
            Ok(hasher.finalize().to_hex().to_string())
        }
        HashAlgorithm::XXH3 => {
            // Fallback to BLAKE3 for now
            let mut hasher = blake3::Hasher::new();
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 { break; }
                hasher.update(&buffer[..n]);
            }
            Ok(hasher.finalize().to_hex().to_string())
        }
    }
}

/// Compute multiple hashes at once (more efficient)
pub fn hash_file_multi(path: &Path, algorithms: &[HashAlgorithm]) -> Result<HashResults> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut buffer = vec![0u8; 8192];
    
    let mut crc32 = crc32fast::Hasher::new();
    let mut md5 = md5::Md5::new();
    let mut sha256 = Sha256::new();
    let mut sha512 = Sha512::new();
    let mut blake3 = blake3::Hasher::new();
    
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 { break; }
        let data = &buffer[..n];
        
        if algorithms.contains(&HashAlgorithm::CRC32) {
            crc32.update(data);
        }
        if algorithms.contains(&HashAlgorithm::MD5) {
            md5.update(data);
        }
        if algorithms.contains(&HashAlgorithm::SHA256) {
            sha256.update(data);
        }
        if algorithms.contains(&HashAlgorithm::SHA512) {
            sha512.update(data);
        }
        if algorithms.contains(&HashAlgorithm::BLAKE3) || algorithms.contains(&HashAlgorithm::XXH3) {
            blake3.update(data);
        }
    }
    
    Ok(HashResults {
        crc32: if algorithms.contains(&HashAlgorithm::CRC32) { Some(format!("{:08x}", crc32.finalize())) } else { None },
        md5: if algorithms.contains(&HashAlgorithm::MD5) { Some(format!("{:x}", md5.finalize())) } else { None },
        sha256: if algorithms.contains(&HashAlgorithm::SHA256) { Some(format!("{:x}", sha256.finalize())) } else { None },
        sha512: if algorithms.contains(&HashAlgorithm::SHA512) { Some(format!("{:x}", sha512.finalize())) } else { None },
        blake3: if algorithms.contains(&HashAlgorithm::BLAKE3) { Some(blake3.finalize().to_hex().to_string()) } else { None },
        xxh3: if algorithms.contains(&HashAlgorithm::XXH3) { Some(blake3.finalize().to_hex().to_string()) } else { None },
    })
}

/// Results from multi-hash computation
#[derive(Debug, Clone, Default)]
pub struct HashResults {
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
    pub blake3: Option<String>,
    pub xxh3: Option<String>,
}

impl HashResults {
    pub fn get(&self, algorithm: HashAlgorithm) -> Option<&str> {
        match algorithm {
            HashAlgorithm::CRC32 => self.crc32.as_deref(),
            HashAlgorithm::MD5 => self.md5.as_deref(),
            HashAlgorithm::SHA256 => self.sha256.as_deref(),
            HashAlgorithm::SHA512 => self.sha512.as_deref(),
            HashAlgorithm::BLAKE3 => self.blake3.as_deref(),
            HashAlgorithm::XXH3 => self.xxh3.as_deref(),
        }
    }
    
    pub fn to_string(&self, algorithm: HashAlgorithm) -> String {
        self.get(algorithm).unwrap_or("N/A").to_string()
    }
}

/// Verify a file against a known hash
pub fn verify_hash(path: &Path, expected: &str, algorithm: HashAlgorithm) -> Result<bool> {
    let computed = hash_file(path, algorithm)?;
    Ok(computed.eq_ignore_ascii_case(expected))
}

/// Generate a hash file (e.g., file.txt.sha256)
pub fn generate_hash_file(path: &Path, algorithm: HashAlgorithm) -> Result<PathBuf> {
    let hash = hash_file(path, algorithm)?;
    let hash_path = path.with_extension(format!("{}{}", path.extension().unwrap_or_default().to_string_lossy(), algorithm.extension()));
    std::fs::write(&hash_path, format!("{}  {}\n", hash, path.file_name().unwrap().to_string_lossy()))?;
    Ok(hash_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;
    
    #[test]
    fn test_hash_file() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(b"hello world").unwrap();
        file.flush().unwrap();
        
        let path = file.path();
        
        let crc32 = hash_file(path, HashAlgorithm::CRC32).unwrap();
        assert_eq!(crc32.len(), 8);
        
        let md5 = hash_file(path, HashAlgorithm::MD5).unwrap();
        assert_eq!(md5.len(), 32);
        
        let sha256 = hash_file(path, HashAlgorithm::SHA256).unwrap();
        assert_eq!(sha256.len(), 64);
        
        let blake3 = hash_file(path, HashAlgorithm::BLAKE3).unwrap();
        assert_eq!(blake3.len(), 64);
    }
    
    #[test]
    fn test_hash_file_multi() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(b"test data").unwrap();
        file.flush().unwrap();
        
        let path = file.path();
        let results = hash_file_multi(path, &[HashAlgorithm::SHA256, HashAlgorithm::BLAKE3]).unwrap();
        
        assert!(results.sha256.is_some());
        assert!(results.blake3.is_some());
        assert!(results.md5.is_none());
    }
    
    #[test]
    fn test_verify_hash() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(b"verify me").unwrap();
        file.flush().unwrap();
        
        let path = file.path();
        let hash = hash_file(path, HashAlgorithm::SHA256).unwrap();
        
        assert!(verify_hash(path, &hash, HashAlgorithm::SHA256).unwrap());
        assert!(!verify_hash(path, "wronghash", HashAlgorithm::SHA256).unwrap());
    }
}