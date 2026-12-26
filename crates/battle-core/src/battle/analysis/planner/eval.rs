//! Evaluation scoring, effective enemy HP/DR modeling, and boss state queries for the rotation planner.

use crate::{Battle, Outcome, battle::Kit, battle::combat_status::DebuffKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct EvalScore {
    /// 0 = Victory, 1 = CompletedNonVictory, 2 = Aborted (budget/AV pruned), 3 = Worst sentinel.
    pub rank: u8,
    pub victory_av: u64,
    pub adjusted_hp: u64,
    pub remaining_toughness: u64,
}

impl EvalScore {
    pub(super) const fn worst() -> Self {
        Self {
            rank: 3,
            victory_av: u64::MAX,
            adjusted_hp: u64::MAX,
            remaining_toughness: u64::MAX,
        }
    }

    pub(super) const fn victory(av_micros: u64) -> Self {
        Self {
            rank: 0,
            victory_av: av_micros,
            adjusted_hp: 0,
            remaining_toughness: 0,
        }
    }

    pub(super) const fn aborted(effective_hp: u64, remaining_toughness: u64) -> Self {
        Self {
            rank: 2,
            victory_av: u64::MAX,
            adjusted_hp: effective_hp,
            remaining_toughness,
        }
    }

    pub(super) fn completed_non_victory(battle: &Battle<'_>, total_encounter_hp: u64) -> Self {
        let penalty = if battle.outcome == Outcome::Defeat {
            total_encounter_hp / 5
        } else {
            0
        };
        Self {
            rank: 1,
            victory_av: u64::MAX,
            adjusted_hp: effective_enemy_hp(battle).saturating_add(penalty),
            remaining_toughness: remaining_targetable_toughness(battle),
        }
    }

    pub(super) fn aborted_from(battle: &Battle<'_>) -> Self {
        Self::aborted(
            effective_enemy_hp(battle),
            remaining_targetable_toughness(battle),
        )
    }

    pub(super) const fn key(self) -> (u8, u64, u64, u64) {
        (
            self.rank,
            self.victory_av,
            self.adjusted_hp,
            self.remaining_toughness,
        )
    }

    pub(super) const fn is_complete(self) -> bool {
        self.rank <= 1
    }
}

pub(super) fn total_encounter_hp(start: &Battle<'_>) -> u64 {
    remaining_enemy_hp(start)
}

/// Combines the five multiplicative enemy damage-reduction sources used by `attack/damage.rs`.
pub(super) fn enemy_active_dr_bp(battle: &Battle<'_>, unit: usize) -> u32 {
    let state = &battle.units[unit].enemy_state;
    let mut remaining_bp = 10_000_u32;
    for dr in [
        state.damage_reduction_bp,
        state.beacon_enhanced_dr_bp,
        battle.as_tenacity_reduction_bp(unit),
        state.incoming_direct_reduction_bp,
        if state.deadlock_target.is_some() {
            state.deadlock_dr_bp
        } else {
            0
        },
    ] {
        if dr > 0 {
            remaining_bp = remaining_bp * 10_000_u32.saturating_sub(dr) / 10_000;
        }
    }
    10_000_u32.saturating_sub(remaining_bp)
}

pub(super) fn remaining_enemy_hp(battle: &Battle<'_>) -> u64 {
    let total_enemy_end = battle
        .plan
        .wave_ends
        .last()
        .copied()
        .unwrap_or(battle.plan.ally_count);
    let current: u64 = battle
        .enemies()
        .filter(|&unit| battle.units[unit].hp > 0)
        .map(|unit| current_enemy_hp_weight(battle, unit))
        .sum();
    let future: u64 = (battle.enemies().end..total_enemy_end)
        .filter(|&unit| !battle.plan.units[unit].kit.starts_dormant())
        .map(|unit| {
            let max_phases = enemy_max_phases(battle, unit);
            u64::from(max_phases).saturating_mul(u64::from(battle.plan.units[unit].stats.hp))
        })
        .sum();
    current.saturating_add(future)
}

fn current_enemy_hp_weight(battle: &Battle<'_>, unit: usize) -> u64 {
    if battle.is_shared_hp_summon(unit) {
        return 0;
    }
    let state = &battle.units[unit];
    if battle.plan.units[unit].kit.starts_dormant() {
        let hp = u64::from(state.hp);
        // Only down-weight summons whose owner is alive and targetable; departed owners (e.g.
        // Doomsday Beast) require killing the parts to expose the boss.
        return if state
            .enemy_state
            .summon_owner
            .is_some_and(|owner| owner != unit && battle.is_targetable(owner))
        {
            hp / 8
        } else {
            hp
        };
    }
    let max_phases = enemy_max_phases(battle, unit);
    let current_phase = if max_phases > 1 {
        state.enemy_state.boss_phase.max(1)
    } else {
        1
    };
    let extra_phases = u64::from(max_phases.saturating_sub(current_phase));
    u64::from(state.hp)
        .saturating_add(extra_phases.saturating_mul(u64::from(battle.effective_max_hp(unit))))
}

fn enemy_max_phases(battle: &Battle<'_>, unit: usize) -> u8 {
    match &battle.plan.units[unit].kit {
        Kit::OfficialEnemy(kit) => kit.max_boss_phases(),
        _ => 1,
    }
}

pub(super) fn effective_enemy_hp(battle: &Battle<'_>) -> u64 {
    let base = remaining_enemy_hp(battle);
    let penalty: u64 = battle
        .enemies()
        .filter(|&unit| {
            battle.units[unit].hp > 0
                && battle.is_targetable(unit)
                && battle.units[unit].toughness > 0
        })
        .map(|unit| {
            if enemy_active_dr_bp(battle, unit) < 2_500 {
                return 0;
            }
            let max_t = u64::from(battle.plan.units[unit].kit.max_toughness()).max(1);
            u64::from(battle.effective_max_hp(unit))
                .saturating_mul(u64::from(battle.units[unit].toughness))
                / (4 * max_t)
        })
        .sum();
    base.saturating_add(penalty)
}

pub(super) fn remaining_targetable_toughness(battle: &Battle<'_>) -> u64 {
    battle
        .enemies()
        .filter(|&unit| battle.units[unit].hp > 0 && battle.is_targetable(unit))
        .map(|unit| u64::from(battle.units[unit].toughness))
        .sum()
}

pub(super) fn primary_boss(battle: &Battle<'_>) -> Option<usize> {
    battle
        .enemies()
        .filter(|&u| battle.units[u].hp > 0 && battle.is_targetable(u))
        .max_by_key(|&u| {
            (
                battle.effective_max_hp(u),
                battle.plan.units[u].kit.max_toughness(),
            )
        })
}

pub(super) fn primary_boss_unbroken(battle: &Battle<'_>) -> bool {
    primary_boss(battle).is_some_and(|boss| battle.units[boss].toughness > 0)
}

pub(super) fn primary_boss_phase(battle: &Battle<'_>) -> u8 {
    primary_boss(battle).map_or(0, |boss| {
        let max_phases = enemy_max_phases(battle, boss);
        if max_phases > 1 {
            battle.units[boss].enemy_state.boss_phase.max(1)
        } else {
            1
        }
    })
}

pub(super) fn has_major_vulnerability_debuff(battle: &Battle<'_>, unit: usize) -> bool {
    let state = &battle.units[unit];
    state.enemy_state.incoming_vulnerability_bp > 0
        || state.enemy_state.temp_vulnerability_bp > 0
        || state.debuffs.iter().any(|debuff| {
            debuff.kind.reduces_defense()
                || matches!(
                    debuff.kind,
                    DebuffKind::Vulnerability
                        | DebuffKind::AllResistanceDown
                        | DebuffKind::Besotted
                        | DebuffKind::SwarmVulnerability { .. }
                )
        })
}

pub(super) fn team_low_hp(battle: &Battle<'_>) -> bool {
    battle.allies().any(|ally| {
        if battle.units[ally].hp == 0 || !battle.is_targetable(ally) {
            return false;
        }
        let max_hp = u64::from(battle.effective_max_hp(ally));
        let hp = u64::from(battle.units[ally].hp);
        let shield = u64::from(battle.shield_amount(ally));
        hp.saturating_mul(100) < max_hp.saturating_mul(45) && shield.saturating_mul(5) < max_hp
    })
}
