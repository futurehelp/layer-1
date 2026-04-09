use libp2p::{
    futures::StreamExt,
    gossipsub, identify, mdns, noise,
    swarm::{NetworkBehaviour, SwarmEvent},
    tcp, yamux, Multiaddr, SwarmBuilder,
};
use monad_core::{Block, SignedTransaction};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{info, warn};

const BLOCKS_TOPIC: &str = "monad/blocks/1";
const TXS_TOPIC: &str = "monad/txs/1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NetworkMessage {
    NewBlock(Block),
    NewTransaction(SignedTransaction),
}

#[derive(NetworkBehaviour)]
struct MonadBehaviour {
    gossipsub: gossipsub::Behaviour,
    mdns: mdns::tokio::Behaviour,
    identify: identify::Behaviour,
}

pub struct NetworkNode {
    port: u16,
}

impl NetworkNode {
    pub fn new(port: u16) -> Self {
        Self { port }
    }

    pub async fn run(
        &self,
        mut outbound_rx: mpsc::Receiver<NetworkMessage>,
        inbound_tx: mpsc::Sender<NetworkMessage>,
        boot_peers: Vec<String>,
    ) -> anyhow::Result<()> {
        let mut swarm = SwarmBuilder::with_new_identity()
            .with_tokio()
            .with_tcp(
                tcp::Config::default(),
                noise::Config::new,
                yamux::Config::default,
            )?
            .with_behaviour(|key| {
                let message_id_fn = |message: &gossipsub::Message| {
                    let mut s = DefaultHasher::new();
                    message.data.hash(&mut s);
                    gossipsub::MessageId::from(s.finish().to_string())
                };

                let gossipsub_config = gossipsub::ConfigBuilder::default()
                    .heartbeat_interval(Duration::from_secs(1))
                    .validation_mode(gossipsub::ValidationMode::Permissive)
                    .message_id_fn(message_id_fn)
                    .build()
                    .expect("valid gossipsub config");

                let gossipsub = gossipsub::Behaviour::new(
                    gossipsub::MessageAuthenticity::Signed(key.clone()),
                    gossipsub_config,
                )
                .expect("valid gossipsub behaviour");

                let mdns = mdns::tokio::Behaviour::new(
                    mdns::Config::default(),
                    key.public().to_peer_id(),
                )
                .expect("valid mdns");

                let identify = identify::Behaviour::new(identify::Config::new(
                    "/monad/1.0.0".into(),
                    key.public(),
                ));

                MonadBehaviour {
                    gossipsub,
                    mdns,
                    identify,
                }
            })?
            .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(60)))
            .build();

        // Subscribe to topics
        let blocks_topic = gossipsub::IdentTopic::new(BLOCKS_TOPIC);
        let txs_topic = gossipsub::IdentTopic::new(TXS_TOPIC);
        swarm.behaviour_mut().gossipsub.subscribe(&blocks_topic)?;
        swarm.behaviour_mut().gossipsub.subscribe(&txs_topic)?;

        // Listen
        let listen_addr: Multiaddr = format!("/ip4/0.0.0.0/tcp/{}", self.port).parse()?;
        swarm.listen_on(listen_addr)?;

        // Connect to boot peers
        for peer in &boot_peers {
            if let Ok(addr) = peer.parse::<Multiaddr>() {
                swarm.dial(addr)?;
                info!("dialing boot peer: {}", peer);
            }
        }

        info!(port = self.port, "p2p network started");

        loop {
            tokio::select! {
                // Handle outbound messages
                Some(msg) = outbound_rx.recv() => {
                    let (topic, data) = match &msg {
                        NetworkMessage::NewBlock(_) => {
                            (blocks_topic.clone(), serde_json::to_vec(&msg).unwrap())
                        }
                        NetworkMessage::NewTransaction(_) => {
                            (txs_topic.clone(), serde_json::to_vec(&msg).unwrap())
                        }
                    };
                    if let Err(e) = swarm.behaviour_mut().gossipsub.publish(topic, data) {
                        warn!("failed to publish message: {}", e);
                    }
                }

                // Handle swarm events
                event = swarm.select_next_some() => {
                    match event {
                        SwarmEvent::Behaviour(MonadBehaviourEvent::Gossipsub(
                            gossipsub::Event::Message { message, .. }
                        )) => {
                            if let Ok(msg) = serde_json::from_slice::<NetworkMessage>(&message.data) {
                                let _ = inbound_tx.send(msg).await;
                            }
                        }
                        SwarmEvent::Behaviour(MonadBehaviourEvent::Mdns(
                            mdns::Event::Discovered(peers)
                        )) => {
                            for (peer_id, _addr) in peers {
                                swarm.behaviour_mut().gossipsub.add_explicit_peer(&peer_id);
                                info!("discovered peer: {}", peer_id);
                            }
                        }
                        SwarmEvent::Behaviour(MonadBehaviourEvent::Mdns(
                            mdns::Event::Expired(peers)
                        )) => {
                            for (peer_id, _addr) in peers {
                                swarm.behaviour_mut().gossipsub.remove_explicit_peer(&peer_id);
                            }
                        }
                        SwarmEvent::NewListenAddr { address, .. } => {
                            info!("listening on {}", address);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
