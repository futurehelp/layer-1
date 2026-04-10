//! Post-Quantum Cryptography Module
//!
//! Implements CRYSTALS-Dilithium (NIST FIPS 204) for quantum-resistant
//! digital signatures. Uses a hybrid scheme: both Ed25519 (classical)
//! and Dilithium (post-quantum) signatures are required for validation.
//!
//! This means even if a quantum computer breaks Ed25519, the Dilithium
//! signature still protects the chain. And if Dilithium has an unforeseen
//! weakness, Ed25519 still holds. Belt AND suspenders.
//!
//! Dilithium-3 (NIST security level 3) provides:
//! - 128-bit post-quantum security
//! - Public key: 1,952 bytes
//! - Signature: 3,293 bytes
//! - Based on Module-LWE (lattice-based) hardness assumption

use monad_core::{Address, H256, keccak256};
use pqcrypto_dilithium::dilithium3;
use pqcrypto_traits::sign::{PublicKey as PqPublicKey, SecretKey as PqSecretKey, SignedMessage, DetachedSignature};
use serde::{Deserialize, Serialize};

/// Post-quantum keypair using CRYSTALS-Dilithium3
pub struct QuantumKeypair {
    public_key: dilithium3::PublicKey,
    secret_key: dilithium3::SecretKey,
}

impl Clone for QuantumKeypair {
    fn clone(&self) -> Self {
        let pk_bytes = self.public_key.as_bytes().to_vec();
        let sk_bytes = self.secret_key.as_bytes().to_vec();
        Self {
            public_key: dilithium3::PublicKey::from_bytes(&pk_bytes).unwrap(),
            secret_key: dilithium3::SecretKey::from_bytes(&sk_bytes).unwrap(),
        }
    }
}

/// A quantum-safe signature (Dilithium3)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuantumSignature {
    pub signature: Vec<u8>,
    pub public_key: Vec<u8>,
    pub algorithm: String,
}

/// Hybrid signature: classical (Ed25519) + post-quantum (Dilithium3)
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HybridSignatureData {
    pub classical_sig: Vec<u8>,
    pub classical_pk: Vec<u8>,
    pub quantum_sig: Vec<u8>,
    pub quantum_pk: Vec<u8>,
    pub algorithm: String,
}

/// Hybrid keypair: Ed25519 + Dilithium3
/// Both signatures must validate for a transaction to be accepted
pub struct HybridKeypair {
    pub classical: super::Keypair,
    pub quantum: QuantumKeypair,
}

impl Clone for HybridKeypair {
    fn clone(&self) -> Self {
        Self {
            classical: self.classical.clone(),
            quantum: self.quantum.clone(),
        }
    }
}

impl QuantumKeypair {
    /// Generate a new Dilithium3 keypair
    pub fn generate() -> Self {
        let (pk, sk) = dilithium3::keypair();
        Self {
            public_key: pk,
            secret_key: sk,
        }
    }

    /// Get public key bytes (1,952 bytes for Dilithium3)
    pub fn public_key_bytes(&self) -> Vec<u8> {
        self.public_key.as_bytes().to_vec()
    }

    /// Sign data with Dilithium3
    pub fn sign(&self, data: &[u8]) -> QuantumSignature {
        let sig = dilithium3::detached_sign(data, &self.secret_key);
        QuantumSignature {
            signature: sig.as_bytes().to_vec(),
            public_key: self.public_key_bytes(),
            algorithm: "CRYSTALS-Dilithium3".to_string(),
        }
    }

    /// Derive address from quantum public key
    pub fn address(&self) -> Address {
        let hash = keccak256(&self.public_key_bytes());
        let mut addr = [0u8; 20];
        addr.copy_from_slice(&hash.0[12..]);
        Address(addr)
    }

    /// Get key sizes for display
    pub fn key_info() -> QuantumKeyInfo {
        QuantumKeyInfo {
            algorithm: "CRYSTALS-Dilithium3".to_string(),
            nist_level: 3,
            public_key_size: 1952,
            secret_key_size: 4016,
            signature_size: 3293,
            hardness: "Module-LWE (Lattice)".to_string(),
            quantum_safe: true,
        }
    }
}

/// Verify a Dilithium3 signature
pub fn verify_quantum_signature(data: &[u8], sig: &QuantumSignature) -> bool {
    let Ok(pk) = dilithium3::PublicKey::from_bytes(&sig.public_key) else {
        return false;
    };
    let Ok(det_sig) = dilithium3::DetachedSignature::from_bytes(&sig.signature) else {
        return false;
    };
    dilithium3::verify_detached_signature(&det_sig, data, &pk).is_ok()
}

impl HybridKeypair {
    /// Generate a new hybrid keypair (Ed25519 + Dilithium3)
    pub fn generate() -> Self {
        Self {
            classical: super::Keypair::generate(),
            quantum: QuantumKeypair::generate(),
        }
    }

    /// Sign data with both classical and quantum signatures
    pub fn hybrid_sign(&self, data: &[u8]) -> HybridSignatureData {
        let classical_sig = self.classical.sign(data);
        let quantum_sig = self.quantum.sign(data);

        HybridSignatureData {
            classical_sig,
            classical_pk: self.classical.public_key_bytes(),
            quantum_sig: quantum_sig.signature,
            quantum_pk: quantum_sig.public_key,
            algorithm: "Ed25519+Dilithium3".to_string(),
        }
    }

    /// Get the classical address
    pub fn address(&self) -> Address {
        self.classical.address()
    }

    /// Get quantum security info
    pub fn security_info() -> HybridSecurityInfo {
        HybridSecurityInfo {
            classical: "Ed25519 (Curve25519)".to_string(),
            quantum: "CRYSTALS-Dilithium3 (NIST FIPS 204)".to_string(),
            mode: "Hybrid (both must validate)".to_string(),
            classical_security_bits: 128,
            quantum_security_bits: 128,
            nist_level: 3,
            total_signature_size: 64 + 3293, // Ed25519 + Dilithium3
            quantum_safe: true,
        }
    }
}

/// Verify a hybrid signature (both classical AND quantum must pass)
pub fn verify_hybrid_signature(data: &[u8], sig: &HybridSignatureData) -> bool {
    // Verify classical (Ed25519)
    if sig.classical_pk.len() != 32 || sig.classical_sig.len() != 64 {
        return false;
    }
    let mut pk_bytes = [0u8; 32];
    pk_bytes.copy_from_slice(&sig.classical_pk);
    let mut sig_bytes = [0u8; 64];
    sig_bytes.copy_from_slice(&sig.classical_sig);

    let Ok(vk) = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes) else {
        return false;
    };
    let ed_sig = ed25519_dalek::Signature::from_bytes(&sig_bytes);
    if vk.verify(data, &ed_sig).is_err() {
        return false;
    }

    // Verify quantum (Dilithium3)
    let q_sig = QuantumSignature {
        signature: sig.quantum_sig.clone(),
        public_key: sig.quantum_pk.clone(),
        algorithm: "CRYSTALS-Dilithium3".to_string(),
    };
    verify_quantum_signature(data, &q_sig)
}

/// Quantum key info for display
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuantumKeyInfo {
    pub algorithm: String,
    pub nist_level: u8,
    pub public_key_size: usize,
    pub secret_key_size: usize,
    pub signature_size: usize,
    pub hardness: String,
    pub quantum_safe: bool,
}

/// Hybrid security info for display
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HybridSecurityInfo {
    pub classical: String,
    pub quantum: String,
    pub mode: String,
    pub classical_security_bits: u32,
    pub quantum_security_bits: u32,
    pub nist_level: u8,
    pub total_signature_size: usize,
    pub quantum_safe: bool,
}

use ed25519_dalek::Verifier;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_quantum_keypair_generation() {
        let qkp = QuantumKeypair::generate();
        let pk = qkp.public_key_bytes();
        assert_eq!(pk.len(), 1952); // Dilithium3 public key size
        assert_ne!(qkp.address(), Address::zero());
    }

    #[test]
    fn test_quantum_sign_and_verify() {
        let qkp = QuantumKeypair::generate();
        let data = b"quantum-resistant transaction data";
        let sig = qkp.sign(data);
        assert!(verify_quantum_signature(data, &sig));
        // Tampered data should fail
        assert!(!verify_quantum_signature(b"tampered", &sig));
    }

    #[test]
    fn test_hybrid_sign_and_verify() {
        let hkp = HybridKeypair::generate();
        let data = b"hybrid quantum+classical signed data";
        let sig = hkp.hybrid_sign(data);
        assert!(verify_hybrid_signature(data, &sig));
        // Tampered data should fail
        assert!(!verify_hybrid_signature(b"tampered", &sig));
    }

    #[test]
    fn test_hybrid_fails_if_classical_tampered() {
        let hkp = HybridKeypair::generate();
        let data = b"test data";
        let mut sig = hkp.hybrid_sign(data);
        // Tamper with classical signature
        sig.classical_sig[0] ^= 0xFF;
        assert!(!verify_hybrid_signature(data, &sig));
    }

    #[test]
    fn test_hybrid_fails_if_quantum_tampered() {
        let hkp = HybridKeypair::generate();
        let data = b"test data";
        let mut sig = hkp.hybrid_sign(data);
        // Tamper with quantum signature
        sig.quantum_sig[0] ^= 0xFF;
        assert!(!verify_hybrid_signature(data, &sig));
    }

    #[test]
    fn test_key_info() {
        let info = QuantumKeypair::key_info();
        assert_eq!(info.nist_level, 3);
        assert!(info.quantum_safe);
        assert_eq!(info.algorithm, "CRYSTALS-Dilithium3");

        let hybrid_info = HybridKeypair::security_info();
        assert!(hybrid_info.quantum_safe);
        assert_eq!(hybrid_info.nist_level, 3);
    }
}
