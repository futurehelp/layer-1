//! MonadBFT-style consensus with real voting rounds
//!
//! Propose → Prevote → Precommit → Commit
//! Requires 2/3+ validators to agree at each stage

use monad_core::*;
use monad_crypto::Keypair;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tracing::info;

/// BFT vote types
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum VoteType {
    Prevote,
    Precommit,
}

/// A vote from a validator
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Vote {
    pub vote_type: VoteType,
    pub block_hash: H256,
    pub block_number: u64,
    pub voter: Address,
    pub signature: Vec<u8>,
    pub round: u64,
}

/// BFT round state
#[derive(Clone, Debug)]
pub struct RoundState {
    pub round: u64,
    pub height: u64,
    pub proposal: Option<Block>,
    pub prevotes: HashMap<Address, Vote>,
    pub precommits: HashMap<Address, Vote>,
    pub committed: bool,
}

impl RoundState {
    pub fn new(height: u64, round: u64) -> Self {
        Self {
            round,
            height,
            proposal: None,
            prevotes: HashMap::new(),
            precommits: HashMap::new(),
            committed: false,
        }
    }

    pub fn prevote_count(&self) -> usize {
        self.prevotes.len()
    }

    pub fn precommit_count(&self) -> usize {
        self.precommits.len()
    }
}

/// BFT validator set
#[derive(Clone, Debug)]
pub struct ValidatorSet {
    pub validators: Vec<ValidatorInfo>,
    threshold: usize, // 2/3 + 1
}

#[derive(Clone, Debug)]
pub struct ValidatorInfo {
    pub address: Address,
    pub public_key: Vec<u8>,
    pub voting_power: u64,
}

impl ValidatorSet {
    pub fn new(validators: Vec<ValidatorInfo>) -> Self {
        let threshold = if validators.is_empty() {
            1
        } else {
            (validators.len() * 2 / 3) + 1
        };
        Self { validators, threshold }
    }

    pub fn threshold(&self) -> usize {
        self.threshold
    }

    pub fn is_validator(&self, addr: &Address) -> bool {
        self.validators.iter().any(|v| v.address == *addr)
    }

    pub fn proposer_for_round(&self, round: u64) -> Option<&ValidatorInfo> {
        if self.validators.is_empty() {
            return None;
        }
        Some(&self.validators[(round as usize) % self.validators.len()])
    }

    pub fn count(&self) -> usize {
        self.validators.len()
    }
}

/// BFT consensus manager
pub struct BftManager {
    pub validator_set: ValidatorSet,
    pub current_round: RoundState,
    keypair: Option<Keypair>,
    finalized_blocks: Vec<(u64, H256)>, // (height, block_hash)
}

impl BftManager {
    pub fn new(validator_set: ValidatorSet, keypair: Option<Keypair>) -> Self {
        Self {
            validator_set,
            current_round: RoundState::new(1, 0),
            keypair,
            finalized_blocks: Vec::new(),
        }
    }

    /// Get the leader for the current round
    pub fn current_leader(&self) -> Option<Address> {
        self.validator_set
            .proposer_for_round(self.current_round.round)
            .map(|v| v.address)
    }

    /// Am I the leader for this round?
    pub fn is_leader(&self) -> bool {
        match (&self.keypair, self.current_leader()) {
            (Some(kp), Some(leader)) => kp.address() == leader,
            _ => self.validator_set.count() == 0, // single-node mode
        }
    }

    /// Propose a block
    pub fn propose(&mut self, block: Block) -> Option<Block> {
        if !self.is_leader() && self.validator_set.count() > 0 {
            return None;
        }
        self.current_round.proposal = Some(block.clone());
        info!(
            height = block.number(),
            round = self.current_round.round,
            "BFT: block proposed"
        );
        Some(block)
    }

    /// Add a prevote
    pub fn add_prevote(&mut self, vote: Vote) -> bool {
        if vote.vote_type != VoteType::Prevote {
            return false;
        }
        if !self.validator_set.is_validator(&vote.voter) && self.validator_set.count() > 0 {
            return false;
        }
        self.current_round.prevotes.insert(vote.voter, vote);

        let has_quorum = self.current_round.prevote_count() >= self.validator_set.threshold();
        if has_quorum {
            info!(
                height = self.current_round.height,
                votes = self.current_round.prevote_count(),
                threshold = self.validator_set.threshold(),
                "BFT: prevote quorum reached"
            );
        }
        has_quorum
    }

    /// Add a precommit
    pub fn add_precommit(&mut self, vote: Vote) -> bool {
        if vote.vote_type != VoteType::Precommit {
            return false;
        }
        if !self.validator_set.is_validator(&vote.voter) && self.validator_set.count() > 0 {
            return false;
        }
        self.current_round.precommits.insert(vote.voter, vote);

        let has_quorum = self.current_round.precommit_count() >= self.validator_set.threshold();
        if has_quorum {
            self.current_round.committed = true;
            if let Some(ref block) = self.current_round.proposal {
                self.finalized_blocks.push((block.number(), block.hash()));
            }
            info!(
                height = self.current_round.height,
                votes = self.current_round.precommit_count(),
                "BFT: block committed"
            );
        }
        has_quorum
    }

    /// Create my own vote
    pub fn create_vote(&self, block_hash: H256, vote_type: VoteType) -> Option<Vote> {
        let kp = self.keypair.as_ref()?;
        let sig = kp.sign(block_hash.as_bytes());
        Some(Vote {
            vote_type,
            block_hash,
            block_number: self.current_round.height,
            voter: kp.address(),
            signature: sig,
            round: self.current_round.round,
        })
    }

    /// Advance to next round/height
    pub fn advance(&mut self) {
        let next_height = self.current_round.height + 1;
        let next_round = self.current_round.round + 1;
        self.current_round = RoundState::new(next_height, next_round);
    }

    /// Was the current round committed?
    pub fn is_committed(&self) -> bool {
        self.current_round.committed
    }

    /// Get finalized block count
    pub fn finalized_count(&self) -> usize {
        self.finalized_blocks.len()
    }

    /// Get BFT status for display
    pub fn status(&self) -> BftStatus {
        BftStatus {
            height: self.current_round.height,
            round: self.current_round.round,
            prevotes: self.current_round.prevote_count(),
            precommits: self.current_round.precommit_count(),
            threshold: self.validator_set.threshold(),
            validators: self.validator_set.count(),
            committed: self.current_round.committed,
            leader: self.current_leader().map(|a| format!("{}", a)),
            finalized_blocks: self.finalized_blocks.len(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BftStatus {
    pub height: u64,
    pub round: u64,
    pub prevotes: usize,
    pub precommits: usize,
    pub threshold: usize,
    pub validators: usize,
    pub committed: bool,
    pub leader: Option<String>,
    pub finalized_blocks: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use monad_crypto::Keypair;

    fn make_validator_set(n: usize) -> (ValidatorSet, Vec<Keypair>) {
        let keypairs: Vec<Keypair> = (0..n).map(|_| Keypair::generate()).collect();
        let validators: Vec<ValidatorInfo> = keypairs.iter().map(|kp| ValidatorInfo {
            address: kp.address(),
            public_key: kp.public_key_bytes(),
            voting_power: 1,
        }).collect();
        (ValidatorSet::new(validators), keypairs)
    }

    #[test]
    fn test_single_validator_bft() {
        let (vset, keys) = make_validator_set(1);
        let mut bft = BftManager::new(vset, Some(keys[0].clone()));
        assert!(bft.is_leader());

        let block = Block::genesis(1, H256::zero());
        let proposed = bft.propose(block.clone());
        assert!(proposed.is_some());

        // Self-prevote
        let prevote = bft.create_vote(block.hash(), VoteType::Prevote).unwrap();
        let quorum = bft.add_prevote(prevote);
        assert!(quorum); // 1/1 = quorum

        // Self-precommit
        let precommit = bft.create_vote(block.hash(), VoteType::Precommit).unwrap();
        let committed = bft.add_precommit(precommit);
        assert!(committed);
        assert!(bft.is_committed());
    }

    #[test]
    fn test_three_validator_bft() {
        let (vset, keys) = make_validator_set(3);
        // threshold = 2/3 * 3 + 1 = 3
        assert_eq!(vset.threshold(), 3);

        let mut bft = BftManager::new(vset, Some(keys[0].clone()));
        let block = Block::genesis(1, H256::zero());
        bft.propose(block.clone());

        // Need 3 prevotes
        for kp in &keys {
            let vote = Vote {
                vote_type: VoteType::Prevote,
                block_hash: block.hash(),
                block_number: 1,
                voter: kp.address(),
                signature: kp.sign(block.hash().as_bytes()),
                round: 0,
            };
            bft.add_prevote(vote);
        }
        assert_eq!(bft.current_round.prevote_count(), 3);

        // Need 3 precommits
        for kp in &keys {
            let vote = Vote {
                vote_type: VoteType::Precommit,
                block_hash: block.hash(),
                block_number: 1,
                voter: kp.address(),
                signature: kp.sign(block.hash().as_bytes()),
                round: 0,
            };
            bft.add_precommit(vote);
        }
        assert!(bft.is_committed());
    }

    #[test]
    fn test_leader_rotation() {
        let (vset, _) = make_validator_set(3);
        let leaders: Vec<Address> = (0..6).map(|r| {
            vset.proposer_for_round(r).unwrap().address
        }).collect();
        // Round-robin: 0,1,2,0,1,2
        assert_eq!(leaders[0], leaders[3]);
        assert_eq!(leaders[1], leaders[4]);
        assert_eq!(leaders[2], leaders[5]);
        assert_ne!(leaders[0], leaders[1]);
    }
}
