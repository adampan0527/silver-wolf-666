//! Smart battle rotation planner coordinating baseline policies, parallel NRPA, pilot fallback, and LNS refinement.

mod burst;
mod dpr;
mod eval;
mod lns;
mod nrpa;
mod policy;
mod robust;
#[cfg(test)]
mod tests;

pub use dpr::{
    DprPolicy, DprSearchOptions, RobustDprSearch, plan_robust_dpr_rotation,
    plan_robust_dpr_rotation_with_options,
};
pub use robust::{RobustVictorySearch, plan_robust_rotation};

use std::num::NonZeroU32;

use super::{VictorySearch, VictorySolution};
use crate::{Action, Battle, BattleError, Command, LogMode, Outcome, PreparedBattle};
use eval::{EvalScore, total_encounter_hp};
use nrpa::{PolicyMap, pick_policy_action};
use policy::{RolloutPolicy, pruned_actions, rollout_with_policy, run_baseline_policies};

const MAX_ROLLOUT_STEPS: usize = 240;

/// Searches for a minimum-AV winning command sequence across the battle horizon:
/// 1. Evaluates 4 practical baseline rollout policies.
/// 2. Runs deterministic multi-round parallel NRPA with canonical-scale policy adaptation.
/// 3. Falls back to a policy-guided pilot pass if no winning rotation has been found yet.
/// 4. Refines the best trajectory with semantic suffix-repair LNS and deferred ultimate shifting.
pub fn plan_smart_rotation(
    plan: &PreparedBattle,
    budget: NonZeroU32,
) -> Result<VictorySearch, BattleError> {
    let mut result = VictorySearch {
        exact: false,
        evaluated: 0,
        budget: budget.get(),
        victory: None,
    };

    let start = Battle::start(plan, LogMode::Off);
    if start.outcome == Outcome::Victory {
        result.exact = true;
        result.victory = Some(VictorySolution {
            av_micros: start.av_micros,
            commands: Vec::new(),
        });
        return Ok(result);
    }
    if start.outcome != Outcome::Ongoing {
        result.exact = true;
        return Ok(result);
    }

    let total_hp = total_encounter_hp(&start);
    let best_policy = run_baseline_policies(&start, total_hp, &mut result)?;
    let remaining = result.budget.saturating_sub(result.evaluated);
    let nrpa_budget = if result.victory.is_some() {
        remaining.saturating_mul(80) / 100
    } else {
        remaining.saturating_mul(85) / 100
    };
    let mut learned_policy = PolicyMap::new();
    if nrpa_budget > 0 {
        let initial_bound = result.victory.as_ref().map_or(u64::MAX, |v| v.av_micros);
        let nrpa_best = nrpa::run_parallel_nrpa(&start, nrpa_budget, initial_bound, total_hp)?;
        result.evaluated = result
            .evaluated
            .saturating_add(nrpa_best.evaluated)
            .min(result.budget);
        if nrpa_best.score.rank == 0 {
            record_victory(&mut result, nrpa_best.score.victory_av, nrpa_best.commands);
        }
        if !nrpa_best.policy.is_empty() {
            learned_policy = nrpa_best.policy;
        }
    }
    if result.victory.is_none() && result.evaluated < result.budget {
        run_pilot_pass(
            start.clone(),
            best_policy,
            &learned_policy,
            total_hp,
            &mut result,
        )?;
    }
    lns::run_lns_refinement(&start, best_policy, &learned_policy, total_hp, &mut result)?;
    let leftover = result.budget.saturating_sub(result.evaluated);
    if let Some(current_av) = result.victory.as_ref().map(|v| v.av_micros)
        && leftover >= 16_000
    {
        let polish_budget = leftover.saturating_mul(3) / 4;
        let polished =
            nrpa::run_polish_nrpa(&start, polish_budget, current_av, total_hp, &learned_policy)?;
        result.evaluated = result
            .evaluated
            .saturating_add(polished.evaluated)
            .min(result.budget);
        if polished.score.rank == 0 && polished.score.victory_av < current_av {
            record_victory(&mut result, polished.score.victory_av, polished.commands);
            if !polished.policy.is_empty() {
                learned_policy = polished.policy;
            }
            if result.evaluated < result.budget {
                lns::run_lns_refinement(
                    &start,
                    best_policy,
                    &learned_policy,
                    total_hp,
                    &mut result,
                )?;
            }
        }
    }

    Ok(result)
}

fn run_pilot_pass(
    mut battle: Battle<'_>,
    policy: RolloutPolicy,
    learned: &PolicyMap,
    total_hp: u64,
    result: &mut VictorySearch,
) -> Result<(), BattleError> {
    let mut prefix = Vec::new();
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || result.evaluated >= result.budget {
            break;
        }
        if result
            .victory
            .as_ref()
            .is_some_and(|best| battle.av_micros >= best.av_micros)
        {
            break;
        }
        let (actions, _) = pruned_actions(&battle);
        if actions.is_empty() {
            break;
        }
        if actions.len() == 1 {
            let only = actions.into_iter().next().unwrap();
            result.evaluated += 1;
            battle.apply(&only)?;
            prefix.push(only);
            if battle.outcome == Outcome::Victory {
                record_victory(result, battle.av_micros, prefix);
                break;
            }
            continue;
        }

        let Some(chosen) = choose_pilot_action(
            &battle, &prefix, &actions, policy, learned, total_hp, result,
        )?
        else {
            break;
        };
        if result.evaluated >= result.budget {
            break;
        }
        result.evaluated += 1;
        battle.apply(&chosen)?;
        prefix.push(chosen);
        if battle.outcome == Outcome::Victory {
            record_victory(result, battle.av_micros, prefix);
            break;
        }
    }
    Ok(())
}

fn choose_pilot_action(
    battle: &Battle<'_>,
    prefix: &[Command],
    actions: &[Command],
    policy: RolloutPolicy,
    learned: &PolicyMap,
    total_hp: u64,
    result: &mut VictorySearch,
) -> Result<Option<Command>, BattleError> {
    let has_ult = actions.iter().any(|cmd| is_ultimate(cmd.action));
    let mut best_action: Option<Command> = None;
    let mut best_score = EvalScore::worst();
    let mut branch_prefix = Vec::with_capacity(prefix.len() + 1);
    branch_prefix.extend_from_slice(prefix);

    for action in actions {
        if result.evaluated >= result.budget {
            break;
        }
        let mut next = battle.clone();
        result.evaluated += 1;
        next.apply(action)?;

        if next.outcome == Outcome::Victory {
            branch_prefix.push(action.clone());
            record_victory(result, next.av_micros, branch_prefix.clone());
            branch_prefix.pop();
            let score = EvalScore::victory(next.av_micros);
            if score.key() < best_score.key() {
                best_score = score;
                best_action = Some(action.clone());
            }
            continue;
        }
        if next.outcome != Outcome::Ongoing
            || result
                .victory
                .as_ref()
                .is_some_and(|best| next.av_micros >= best.av_micros)
        {
            continue;
        }

        branch_prefix.push(action.clone());
        let mut score = if !learned.is_empty() {
            pilot_learned_rollout(next.clone(), &branch_prefix, learned, total_hp, result)?
        } else {
            rollout_with_policy(next.clone(), &branch_prefix, policy, total_hp, result, true)?
        };
        if has_ult
            && !is_ultimate(action.action)
            && policy != RolloutPolicy::HoldUltUnbroken
            && result.evaluated < result.budget
        {
            let hold_score = rollout_with_policy(
                next,
                &branch_prefix,
                RolloutPolicy::HoldUltUnbroken,
                total_hp,
                result,
                true,
            )?;
            if hold_score.key() < score.key() {
                score = hold_score;
            }
        }
        branch_prefix.pop();

        if score.key() < best_score.key() {
            best_score = score;
            best_action = Some(action.clone());
        }
    }

    Ok(best_action)
}

fn pilot_learned_rollout(
    mut battle: Battle<'_>,
    prefix: &[Command],
    learned: &PolicyMap,
    total_hp: u64,
    result: &mut VictorySearch,
) -> Result<EvalScore, BattleError> {
    let mut suffix = Vec::new();
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing
            || result
                .victory
                .as_ref()
                .is_some_and(|best| battle.av_micros >= best.av_micros)
        {
            break;
        }
        if result.evaluated >= result.budget {
            budget_exhausted = true;
            break;
        }
        let Some(command) = pick_policy_action(&battle, learned) else {
            break;
        };
        result.evaluated += 1;
        battle.apply(&command)?;
        suffix.push(command);
    }
    if battle.outcome == Outcome::Victory {
        let av = battle.av_micros;
        if result
            .victory
            .as_ref()
            .is_none_or(|best| av < best.av_micros)
        {
            let mut full = Vec::with_capacity(prefix.len() + suffix.len());
            full.extend_from_slice(prefix);
            full.extend(suffix);
            record_victory(result, av, full);
        }
        return Ok(EvalScore::victory(av));
    }
    if budget_exhausted {
        return Ok(EvalScore::aborted_from(&battle));
    }
    Ok(EvalScore::completed_non_victory(&battle, total_hp))
}

pub(super) fn is_ultimate(action: Action) -> bool {
    matches!(action, Action::Ultimate | Action::EnhancedUltimate)
}

pub(super) fn same_choice(a: &Command, b: &Command) -> bool {
    a.actor_id == b.actor_id && a.action == b.action && a.target_id == b.target_id
}

pub(super) fn record_victory(result: &mut VictorySearch, av_micros: u64, commands: Vec<Command>) {
    if result
        .victory
        .as_ref()
        .is_none_or(|best| av_micros < best.av_micros)
    {
        result.victory = Some(VictorySolution {
            av_micros,
            commands,
        });
    }
}
