pub mod quantum;

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey, Signature};
use monad_core::{Address, SignedTransaction, Transaction, keccak256};

pub use quantum::{QuantumKeypair, QuantumSignature, HybridKeypair};

/// A keypair for signing transactions (classical Ed25519)
#[derive(Clone)]
pub struct Keypair {
    signing_key: SigningKey,
}

impl Keypair {
    /// Generate a new random keypair
    pub fn generate() -> Self {
        let mut rng = rand::thread_rng();
        let signing_key = SigningKey::generate(&mut rng);
        Self { signing_key }
    }

    /// Create from a 32-byte seed
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let signing_key = SigningKey::from_bytes(seed);
        Self { signing_key }
    }

    /// Get the public key bytes
    pub fn public_key_bytes(&self) -> Vec<u8> {
        self.signing_key.verifying_key().to_bytes().to_vec()
    }

    /// Derive address from public key (last 20 bytes of keccak256)
    pub fn address(&self) -> Address {
        let pk_bytes = self.public_key_bytes();
        let hash = keccak256(&pk_bytes);
        let mut addr = [0u8; 20];
        addr.copy_from_slice(&hash.0[12..]);
        Address(addr)
    }

    /// Sign a transaction
    pub fn sign_transaction(&self, tx: Transaction) -> SignedTransaction {
        let tx_hash = tx.hash();
        let signature = self.signing_key.sign(tx_hash.as_bytes());
        SignedTransaction {
            transaction: tx,
            signature: signature.to_bytes().to_vec(),
            public_key: self.public_key_bytes(),
        }
    }

    /// Sign arbitrary data
    pub fn sign(&self, data: &[u8]) -> Vec<u8> {
        let signature = self.signing_key.sign(data);
        signature.to_bytes().to_vec()
    }

    /// Export private key as hex
    pub fn private_key_hex(&self) -> String {
        hex::encode(self.signing_key.to_bytes())
    }

    /// Import from private key hex
    pub fn from_private_key_hex(hex_str: &str) -> Result<Self, String> {
        let bytes = hex::decode(hex_str).map_err(|e| e.to_string())?;
        if bytes.len() != 32 {
            return Err("private key must be 32 bytes".into());
        }
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&bytes);
        Ok(Self::from_seed(&seed))
    }

    /// Upgrade to a hybrid quantum-safe keypair
    pub fn to_hybrid(&self) -> HybridKeypair {
        let quantum = QuantumKeypair::generate();
        HybridKeypair {
            classical: self.clone(),
            quantum,
        }
    }
}

/// Verify a signed transaction (classical Ed25519)
pub fn verify_signature(signed_tx: &SignedTransaction) -> bool {
    if signed_tx.public_key.len() != 32 || signed_tx.signature.len() != 64 {
        return false;
    }

    let mut pk_bytes = [0u8; 32];
    pk_bytes.copy_from_slice(&signed_tx.public_key);

    let mut sig_bytes = [0u8; 64];
    sig_bytes.copy_from_slice(&signed_tx.signature);

    let Ok(verifying_key) = VerifyingKey::from_bytes(&pk_bytes) else {
        return false;
    };
    let signature = Signature::from_bytes(&sig_bytes);

    let tx_hash = signed_tx.transaction.hash();
    verifying_key.verify(tx_hash.as_bytes(), &signature).is_ok()
}

/// Derive address from public key bytes
pub fn address_from_public_key(public_key: &[u8]) -> Address {
    let hash = keccak256(public_key);
    let mut addr = [0u8; 20];
    addr.copy_from_slice(&hash.0[12..]);
    Address(addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use monad_core::U256;

    #[test]
    fn test_keypair_generation() {
        let kp = Keypair::generate();
        let addr = kp.address();
        assert_ne!(addr, Address::zero());
    }

    #[test]
    fn test_sign_and_verify() {
        let kp = Keypair::generate();
        let tx = Transaction::transfer(
            kp.address(),
            Address::zero(),
            U256::from_u64(100),
            0,
        );
        let signed = kp.sign_transaction(tx);
        assert!(verify_signature(&signed));
    }

    #[test]
    fn test_private_key_roundtrip() {
        let kp = Keypair::generate();
        let hex_key = kp.private_key_hex();
        let kp2 = Keypair::from_private_key_hex(&hex_key).unwrap();
        assert_eq!(kp.address(), kp2.address());
    }
}
