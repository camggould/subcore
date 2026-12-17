//! Pure-Rust outcome-driven cross-channel instinct router (0 LLM tokens).
//! Routes autonomous companion instincts generically across ALL conversation surfaces—human DMs,
//! sibling peer DMs, and any group room—via an online `LinUcbArm` contextual bandit (no static cooldowns).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::core::channel_memory::MemoryChannelScope;
use crate::core::substrate::policy::LinUcbArm;

pub const CHANNEL_INSTINCT_POLICY_KV_KEY: &str = "channel_instinct_policy_v1";
pub const DEFAULT_OUTCOME_WINDOW_MINS: i64 = 45;
const CTX_DIM: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstinctChannel {
    UserDm,
    GroupRoom { room_id: String, room_name: String },
    PeerDm { thread_id: String, peer_id: String, peer_name: String },
}

impl InstinctChannel {
    pub fn channel_key(&self) -> String {
        match self { Self::UserDm => "user_dm".into(), Self::GroupRoom { room_id, .. } => format!("room:{room_id}"), Self::PeerDm { thread_id, .. } => format!("peer_dm:{thread_id}") }
    }
    pub fn is_dm(&self) -> bool { matches!(self, Self::UserDm | Self::PeerDm { .. }) }
    pub fn memory_scope(&self) -> MemoryChannelScope {
        match self {
            Self::UserDm => MemoryChannelScope::user_dm(),
            Self::GroupRoom { room_id, room_name } => MemoryChannelScope::group_room(room_id.clone(), room_name.clone()),
            Self::PeerDm { thread_id, peer_id, peer_name } => MemoryChannelScope::peer_dm(thread_id.clone(), peer_id.clone(), peer_name.clone()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChannelCandidate {
    pub agent_id: String, pub channel: InstinctChannel, pub energy: f64, pub curiosity_debt: f64,
    pub creative_itch: f64, pub social_saturation: f64, pub last_message_at: Option<DateTime<Utc>>,
    pub last_sender_is_self: bool, pub message_count: usize, pub memory_affinity: f64, pub quiet_hours_or_dnd: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstinctDispatchOutcome { Posted, Quiet, SkippedOrError }

#[derive(Debug, Clone)]
pub struct SettledInstinctOutcome { pub channel: InstinctChannel, pub reward: f64, pub replied: bool, pub reply_from_human: bool }

#[derive(Debug, Clone)]
pub struct SelectedInstinct { pub agent_id: String, pub channel: InstinctChannel, pub score: f64, pub context: [f64; CTX_DIM] }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelStats {
    pub last_instinct_at: Option<DateTime<Utc>>, pub engagement_ema: f64,
    pub posts: u64, pub replies: u64, pub ignores: u64, pub quiet_declines: u64,
}
impl Default for ChannelStats {
    fn default() -> Self { Self { last_instinct_at: None, engagement_ema: 0.50, posts: 0, replies: 0, ignores: 0, quiet_declines: 0 } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingInstinctOutcome { pub channel: InstinctChannel, pub posted_at: DateTime<Utc>, pub context: Vec<f64> }

/// Per-agent learned cross-channel instinct policy persisted in SQLite KV.
/// Context (`D=10`): `[bias, energy, drive, memory_affinity, idle_recency, last_sender_self, since_own_post, channel_ema, is_dm, user_dm_quiet_dnd]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelInstinctPolicy {
    pub arm: LinUcbArm, pub speak_threshold: f64,
    pub channels: HashMap<String, ChannelStats>, pub pending: HashMap<String, PendingInstinctOutcome>,
}

impl Default for ChannelInstinctPolicy {
    fn default() -> Self {
        let prior_b = vec![-0.18, 0.16, 0.22, 0.36, 0.10, -0.22, 0.14, 0.24, 0.02, -0.85];
        Self { arm: LinUcbArm::new(CTX_DIM, prior_b, 0.18), speak_threshold: 0.28, channels: HashMap::new(), pending: HashMap::new() }
    }
}

impl ChannelInstinctPolicy {
    pub fn from_persisted(json: Option<&str>) -> Self {
        json.and_then(|s| serde_json::from_str::<Self>(s).ok())
            .filter(|p| p.arm.dim == CTX_DIM && p.arm.a_inv.len() == CTX_DIM * CTX_DIM && p.arm.b.len() == CTX_DIM)
            .unwrap_or_default()
    }

    pub fn encode_context(&self, c: &ChannelCandidate, now: DateTime<Utc>) -> [f64; CTX_DIM] {
        let stats = self.channels.get(&c.channel.channel_key());
        let drive = (c.curiosity_debt.clamp(0.0, 1.0) * 0.40 + c.creative_itch.clamp(0.0, 1.0) * 0.40 + (1.0 - c.social_saturation.clamp(0.0, 1.0)) * 0.20).clamp(0.0, 1.0);
        let idle = match c.last_message_at {
            Some(ts) => 1.0 - (-((now - ts).num_minutes().max(0) as f64) / 60.0).exp(),
            None => if c.message_count == 0 { 0.45 } else { 0.70 },
        };
        let since_own = stats.and_then(|s| s.last_instinct_at).map(|ts| 1.0 - (-((now - ts).num_minutes().max(0) as f64) / 90.0).exp()).unwrap_or(1.0);
        let ema = stats.map(|s| s.engagement_ema).unwrap_or(0.50).clamp(0.0, 1.0);
        let dnd = if matches!(c.channel, InstinctChannel::UserDm) && c.quiet_hours_or_dnd { 1.0 } else { 0.0 };
        [1.0, c.energy.clamp(0.0, 1.0), drive, c.memory_affinity.clamp(0.0, 1.0), idle, if c.last_sender_is_self { 1.0 } else { 0.0 }, since_own, ema, if c.channel.is_dm() { 1.0 } else { 0.0 }, dnd]
    }

    pub fn evaluate_candidate(&self, c: &ChannelCandidate, now: DateTime<Utc>) -> Option<(f64, [f64; CTX_DIM])> {
        if self.pending.contains_key(&c.channel.channel_key()) { return None; }
        let ctx = self.encode_context(c, now);
        let score = self.arm.score(&ctx);
        (score >= self.speak_threshold).then_some((score, ctx))
    }

    pub fn record_outcome(&mut self, channel: &InstinctChannel, context: &[f64; CTX_DIM], now: DateTime<Utc>, outcome: InstinctDispatchOutcome, locked: bool) {
        if outcome == InstinctDispatchOutcome::SkippedOrError { return; }
        let key = channel.channel_key();
        let stats = self.channels.entry(key.clone()).or_default();
        stats.last_instinct_at = Some(now);
        match outcome {
            InstinctDispatchOutcome::Posted => {
                stats.posts = stats.posts.saturating_add(1);
                self.pending.insert(key, PendingInstinctOutcome { channel: channel.clone(), posted_at: now, context: context.to_vec() });
            }
            InstinctDispatchOutcome::Quiet => {
                stats.quiet_declines = stats.quiet_declines.saturating_add(1);
                self.arm.update(context, -0.25, locked);
            }
            InstinctDispatchOutcome::SkippedOrError => {}
        }
    }

    pub fn record_dispatch(&mut self, channel: &InstinctChannel, context: &[f64; CTX_DIM], now: DateTime<Utc>, posted: bool, locked: bool) {
        self.record_outcome(channel, context, now, if posted { InstinctDispatchOutcome::Posted } else { InstinctDispatchOutcome::Quiet }, locked);
    }

    pub fn settle_pending(
        &mut self, ch_key: &str, latest_other_reply_at: Option<DateTime<Utc>>, reply_from_human: bool,
        now: DateTime<Utc>, window_mins: i64, locked: bool,
    ) -> Option<SettledInstinctOutcome> {
        let p = self.pending.get(ch_key)?;
        let replied = latest_other_reply_at.is_some_and(|ts| ts > p.posted_at);
        if !replied && (now - p.posted_at).num_minutes() < window_mins.max(1) { return None; }
        let settled = self.pending.remove(ch_key)?;
        let reward = if replied { if reply_from_human { 0.95 } else { 0.78 } } else { -0.45 };
        if settled.context.len() == CTX_DIM { self.arm.update(&settled.context, reward, locked); }
        let stats = self.channels.entry(ch_key.to_string()).or_default();
        if replied {
            stats.replies = stats.replies.saturating_add(1);
            stats.engagement_ema = (stats.engagement_ema * 0.75 + 0.25).clamp(0.0, 1.0);
        } else {
            stats.ignores = stats.ignores.saturating_add(1);
            stats.engagement_ema = (stats.engagement_ema * 0.75).clamp(0.0, 1.0);
        }
        Some(SettledInstinctOutcome { channel: settled.channel, reward, replied, reply_from_human })
    }
}

pub fn select_best_across_agents(policies: &HashMap<String, ChannelInstinctPolicy>, candidates: &[ChannelCandidate], now: DateTime<Utc>) -> Option<SelectedInstinct> {
    let mut best: Option<SelectedInstinct> = None;
    for c in candidates {
        let Some((score, context)) = policies.get(&c.agent_id).and_then(|p| p.evaluate_candidate(c, now)) else { continue; };
        if best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(SelectedInstinct { agent_id: c.agent_id.clone(), channel: c.channel.clone(), score, context });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    fn cand(agent_id: &str, channel: InstinctChannel, now: DateTime<Utc>) -> ChannelCandidate {
        ChannelCandidate {
            agent_id: agent_id.into(), channel, energy: 0.80, curiosity_debt: 0.65, creative_itch: 0.60, social_saturation: 0.20,
            last_message_at: Some(now - ChronoDuration::minutes(35)), last_sender_is_self: false, message_count: 6, memory_affinity: 0.55, quiet_hours_or_dnd: false,
        }
    }

    #[test]
    fn routes_generically_by_associative_affinity_without_static_cooldowns() {
        let t0 = Utc::now();
        let mut policies = HashMap::from([("alpha".into(), ChannelInstinctPolicy::default())]);
        let (mut c_gen, mut c_lab, mut c_peer) = (
            cand("alpha", InstinctChannel::GroupRoom { room_id: "general".into(), room_name: "General".into() }, t0),
            cand("alpha", InstinctChannel::GroupRoom { room_id: "audio-lab".into(), room_name: "Audio Lab".into() }, t0),
            cand("alpha", InstinctChannel::PeerDm { thread_id: "alpha__beta".into(), peer_id: "beta".into(), peer_name: "Beta".into() }, t0),
        );
        (c_gen.memory_affinity, c_lab.memory_affinity, c_peer.memory_affinity) = (0.10, 0.85, 0.70);

        let pick1 = select_best_across_agents(&policies, &[c_gen.clone(), c_lab.clone(), c_peer.clone()], t0).unwrap();
        assert_eq!(pick1.channel, c_lab.channel);
        policies.get_mut("alpha").unwrap().record_dispatch(&pick1.channel, &pick1.context, t0, true, false);
        let pick2 = select_best_across_agents(&policies, &[c_gen, c_lab.clone(), c_peer.clone()], t0 + ChronoDuration::minutes(2)).unwrap();
        assert_eq!(pick2.channel, c_peer.channel);
        let t_reply = t0 + ChronoDuration::minutes(3);
        let settled = policies.get_mut("alpha").unwrap().settle_pending("room:audio-lab", Some(t_reply), true, t_reply, DEFAULT_OUTCOME_WINDOW_MINS, false).unwrap();
        assert_eq!(settled.reward, 0.95);
        assert!(settled.replied && settled.reply_from_human);
        assert!(policies["alpha"].evaluate_candidate(&c_lab, t_reply + ChronoDuration::seconds(10)).is_some());

        let before_err = policies["alpha"].arm.score(&pick2.context);
        policies.get_mut("alpha").unwrap().record_outcome(&pick2.channel, &pick2.context, t_reply, InstinctDispatchOutcome::SkippedOrError, false);
        assert_eq!(policies["alpha"].arm.score(&pick2.context), before_err);
    }

    #[test]
    fn learns_where_and_when_to_speak_from_replies_ignores_and_quiet_declines() {
        let (mut pol, t0) = (ChannelInstinctPolicy::default(), Utc::now());
        let lively = cand("alpha", InstinctChannel::PeerDm { thread_id: "alpha__beta".into(), peer_id: "beta".into(), peer_name: "Beta".into() }, t0);
        let dead = cand("alpha", InstinctChannel::GroupRoom { room_id: "quiet-room".into(), room_name: "Quiet".into() }, t0);
        for i in 0..6 {
            let ti = t0 + ChronoDuration::hours(i * 2);
            let ctx_l = pol.encode_context(&lively, ti);
            pol.record_dispatch(&lively.channel, &ctx_l, ti, true, false);
            pol.settle_pending(&lively.channel.channel_key(), Some(ti + ChronoDuration::minutes(5)), false, ti + ChronoDuration::minutes(6), DEFAULT_OUTCOME_WINDOW_MINS, false);
            let ctx_d = pol.encode_context(&dead, ti);
            pol.record_dispatch(&dead.channel, &ctx_d, ti, true, false);
            pol.settle_pending(&dead.channel.channel_key(), None, false, ti + ChronoDuration::minutes(50), DEFAULT_OUTCOME_WINDOW_MINS, false);
        }
        let t_eval = t0 + ChronoDuration::hours(20);
        assert!(pol.arm.score(&pol.encode_context(&lively, t_eval)) > pol.arm.score(&pol.encode_context(&dead, t_eval)) + 0.15);
        let mut dbl = cand("alpha", InstinctChannel::UserDm, t_eval);
        dbl.last_sender_is_self = true;
        let before = pol.arm.score(&pol.encode_context(&dbl, t_eval));
        for i in 0..5 {
            let ti = t_eval + ChronoDuration::hours(i * 2);
            let ctx = pol.encode_context(&dbl, ti);
            pol.record_dispatch(&dbl.channel, &ctx, ti, false, false);
        }
        assert!(pol.arm.score(&pol.encode_context(&dbl, t_eval + ChronoDuration::hours(12))) < before);
        let restored = ChannelInstinctPolicy::from_persisted(Some(&serde_json::to_string(&pol).unwrap()));
        assert_eq!(restored.channels[&lively.channel.channel_key()].replies, 6);
        assert_eq!(restored.channels[&dead.channel.channel_key()].ignores, 6);
    }
}
