//! Originating chat/channel metadata for Studio sessions.
//!
//! Tracks whether a Studio run was spawned from a 1-on-1 user DM, a specific shared Backchannel
//! room (`"general"` or a custom room), or a direct agent-to-agent Peer DM thread so completion
//! handoffs, live activity indicators, queued commitments, and rebuild recoveries always route
//! back to the originating conversation instead of defaulting to 1-on-1 DM.

use serde::{Deserialize, Serialize};

use crate::core::commitment::CommitmentChannel;
use crate::core::peer_dms::peer_thread_id;
use crate::core::rooms::DEFAULT_ROOM_ID;

fn default_backchannel_room_id() -> String {
    DEFAULT_ROOM_ID.to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "channel", rename_all = "snake_case")]
pub enum StudioOrigin {
    /// Human's 1-on-1 DM chat with this agent (also default for autonomous impulses).
    #[default]
    Dm,
    /// Shared Backchannel room (`"general"` or a custom room ID).
    Backchannel {
        #[serde(default = "default_backchannel_room_id")]
        room_id: String,
    },
    /// Direct 1-on-1 peer DM thread with a sibling agent.
    PeerDm {
        peer_id: String,
        peer_name: String,
        #[serde(default)]
        thread_id: Option<String>,
    },
}

impl StudioOrigin {
    pub fn backchannel(room_id: impl Into<String>) -> Self {
        let raw = room_id.into();
        let trimmed = raw.trim();
        let normalized = if trimmed.is_empty() {
            DEFAULT_ROOM_ID.to_string()
        } else {
            trimmed.to_string()
        };
        Self::Backchannel {
            room_id: normalized,
        }
    }

    pub fn peer_dm(
        self_agent_id: &str,
        peer_id: impl Into<String>,
        peer_name: impl Into<String>,
    ) -> Self {
        let raw_id = peer_id.into();
        let clean_id = raw_id.trim().to_string();
        if clean_id.is_empty() || clean_id.eq_ignore_ascii_case(self_agent_id.trim()) {
            return Self::Dm;
        }
        let raw_name = peer_name.into();
        let clean_name = raw_name.trim().to_string();
        let effective_name = if clean_name.is_empty() {
            clean_id.clone()
        } else {
            clean_name
        };
        let thread_id = peer_thread_id(self_agent_id, &clean_id)
            .ok()
            .map(|(tid, _)| tid);
        Self::PeerDm {
            peer_id: clean_id,
            peer_name: effective_name,
            thread_id,
        }
    }

    pub fn from_dispatch(
        self_agent_id: &str,
        channel: CommitmentChannel,
        room_id: Option<&str>,
        peer_id: Option<&str>,
        peer_name: Option<&str>,
    ) -> Self {
        match channel {
            CommitmentChannel::Dm => Self::Dm,
            CommitmentChannel::Backchannel => Self::backchannel(room_id.unwrap_or(DEFAULT_ROOM_ID)),
            CommitmentChannel::PeerDm => match peer_id.map(str::trim).filter(|s| !s.is_empty()) {
                Some(pid) => Self::peer_dm(
                    self_agent_id,
                    pid,
                    peer_name
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(pid),
                ),
                None => Self::Dm,
            },
        }
    }

    pub fn channel(&self) -> CommitmentChannel {
        match self {
            Self::Dm => CommitmentChannel::Dm,
            Self::Backchannel { .. } => CommitmentChannel::Backchannel,
            Self::PeerDm { .. } => CommitmentChannel::PeerDm,
        }
    }

    pub fn channel_str(&self) -> &'static str {
        self.channel().as_str()
    }

    pub fn is_dm(&self) -> bool {
        matches!(self, Self::Dm)
    }

    pub fn room_id(&self) -> Option<&str> {
        match self {
            Self::Backchannel { room_id } => Some(room_id.as_str()),
            _ => None,
        }
    }

    pub fn peer_id(&self) -> Option<&str> {
        match self {
            Self::PeerDm { peer_id, .. } => Some(peer_id.as_str()),
            _ => None,
        }
    }

    pub fn peer_name(&self) -> Option<&str> {
        match self {
            Self::PeerDm { peer_name, .. } => Some(peer_name.as_str()),
            _ => None,
        }
    }

    pub fn describe_for_prompt(&self, user_name: &str) -> String {
        match self {
            Self::Dm => format!("1-on-1 DM with {user_name}"),
            Self::Backchannel { room_id } if room_id == DEFAULT_ROOM_ID => {
                "Shared Backchannel (#general)".to_string()
            }
            Self::Backchannel { room_id } => format!("Shared Backchannel room #{room_id}"),
            Self::PeerDm { peer_name, .. } => format!("Direct peer DM with {peer_name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructs_and_serializes_all_origin_variants() {
        let dm = StudioOrigin::Dm;
        assert_eq!(dm.channel(), CommitmentChannel::Dm);
        assert!(dm.is_dm());
        let dm_json = serde_json::to_string(&dm).unwrap();
        assert_eq!(serde_json::from_str::<StudioOrigin>(&dm_json).unwrap(), dm);

        let general = StudioOrigin::backchannel("  ");
        assert_eq!(general.room_id(), Some(DEFAULT_ROOM_ID));

        let custom = StudioOrigin::backchannel("audio-lab");
        assert_eq!(custom.channel(), CommitmentChannel::Backchannel);
        assert_eq!(custom.room_id(), Some("audio-lab"));
        let custom_json = serde_json::to_string(&custom).unwrap();
        assert_eq!(
            serde_json::from_str::<StudioOrigin>(&custom_json).unwrap(),
            custom
        );

        let peer = StudioOrigin::peer_dm("beta", "alpha", "Alpha");
        assert_eq!(peer.channel(), CommitmentChannel::PeerDm);
        assert_eq!(peer.peer_id(), Some("alpha"));
        assert_eq!(peer.peer_name(), Some("Alpha"));
        assert_eq!(
            peer,
            StudioOrigin::PeerDm {
                peer_id: "alpha".into(),
                peer_name: "Alpha".into(),
                thread_id: Some("alpha__beta".into()),
            }
        );
        let peer_json = serde_json::to_string(&peer).unwrap();
        assert_eq!(
            serde_json::from_str::<StudioOrigin>(&peer_json).unwrap(),
            peer
        );
    }

    #[test]
    fn peer_dm_rejects_self_or_empty_and_from_dispatch_preserves_channel_target() {
        assert_eq!(StudioOrigin::peer_dm("alpha", "alpha", "Alpha"), StudioOrigin::Dm);
        assert_eq!(StudioOrigin::peer_dm("alpha", "  ", "Nobody"), StudioOrigin::Dm);

        assert_eq!(
            StudioOrigin::from_dispatch(
                "alpha",
                CommitmentChannel::Backchannel,
                Some("design-critique"),
                None,
                None,
            ),
            StudioOrigin::Backchannel {
                room_id: "design-critique".into()
            }
        );
        assert_eq!(
            StudioOrigin::from_dispatch(
                "alpha",
                CommitmentChannel::PeerDm,
                None,
                Some("beta"),
                Some("Beta"),
            ),
            StudioOrigin::PeerDm {
                peer_id: "beta".into(),
                peer_name: "Beta".into(),
                thread_id: Some("alpha__beta".into()),
            }
        );
        assert_eq!(
            StudioOrigin::from_dispatch("alpha", CommitmentChannel::PeerDm, None, None, None),
            StudioOrigin::Dm
        );
    }
}
