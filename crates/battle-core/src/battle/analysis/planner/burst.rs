//! Generic multi-press `keeps_turn` burst-spend LNS operator bridging multi-step AV plateaus.

use super::{
    is_ultimate,
    lns::{
        RepairCtx, improved_over, replay_suffix_with_repair, snapshot_states as single_snapshots,
        within_av_bound,
    },
    policy::pruned_actions,
    record_victory,
    robust::{
        RobustState,
        lns::{BranchEval, FocusTarget, snapshot_states as robust_snapshots, try_branch_variants},
    },
};
use crate::{Action, Battle, BattleError, Command, Outcome, VictorySearch};

const MAX_BURST_PRESSES: usize = 20;

struct BurstRun {
    run_start: usize,
    finisher_idx: usize,
    actor: usize,
    current_k: usize,
    skill_target: Option<String>,
    finisher_hint: Option<(Action, Option<String>)>,
}

/// Scans `template` and its pre-step `states` for contiguous `keeps_turn` Skill turns.
fn collect_burst_runs(states: &[Battle<'_>], template: &[Command]) -> Vec<BurstRun> {
    let mut runs = Vec::new();
    let mut idx = 0_usize;
    while idx < states.len() {
        let battle = &states[idx];
        let cmd = &template[idx];
        let Some(actor) = battle.ordinary_actor else {
            idx += 1;
            continue;
        };
        if battle.plan.units[actor].id != cmd.actor_id
            || is_ultimate(cmd.action)
            || !battle
                .mechanics(actor)
                .is_some_and(|rules| rules.keeps_turn(Action::Skill))
        {
            idx += 1;
            continue;
        }
        let actor_id = battle.plan.units[actor].id.as_str();
        let start_av = battle.av_micros;
        let mut pos = idx;
        let mut skill_target = None;
        while pos < states.len()
            && template[pos].actor_id == actor_id
            && template[pos].action == Action::Skill
            && states[pos].ordinary_actor == Some(actor)
            && states[pos].av_micros == start_av
        {
            if skill_target.is_none() {
                skill_target = template[pos].target_id.clone();
            }
            pos += 1;
        }
        let current_k = pos - idx;
        let (finisher_idx, finisher_hint) = if pos < states.len()
            && template[pos].actor_id == actor_id
            && states[pos].ordinary_actor == Some(actor)
            && states[pos].av_micros == start_av
            && !is_ultimate(template[pos].action)
        {
            (
                pos,
                Some((template[pos].action, template[pos].target_id.clone())),
            )
        } else if current_k > 0 {
            (pos - 1, None)
        } else {
            idx += 1;
            continue;
        };
        runs.push(BurstRun {
            run_start: idx,
            finisher_idx,
            actor,
            current_k,
            skill_target,
            finisher_hint,
        });
        idx = finisher_idx + 1;
    }
    runs
}

fn find_skill_command(
    battle: &Battle<'_>,
    actor_id: &str,
    preferred_target: Option<&str>,
) -> Option<Command> {
    let (actions, _) = pruned_actions(battle);
    if let Some(target) = preferred_target
        && let Some(cmd) = actions.iter().find(|cmd| {
            cmd.actor_id == actor_id
                && cmd.action == Action::Skill
                && cmd.target_id.as_deref() == Some(target)
        })
    {
        return Some(cmd.clone());
    }
    actions
        .into_iter()
        .find(|cmd| cmd.actor_id == actor_id && cmd.action == Action::Skill)
}

fn find_finisher_command(
    battle: &Battle<'_>,
    actor_id: &str,
    hint: Option<(Action, Option<&str>)>,
) -> Option<Command> {
    let (actions, _) = pruned_actions(battle);
    let finishers: Vec<Command> = actions
        .into_iter()
        .filter(|cmd| {
            cmd.actor_id == actor_id && cmd.action != Action::Skill && !is_ultimate(cmd.action)
        })
        .collect();
    if let Some((action, target)) = hint {
        if let Some(exact) = finishers
            .iter()
            .find(|cmd| cmd.action == action && cmd.target_id.as_deref() == target)
        {
            return Some(exact.clone());
        }
        if let Some(same_action) = finishers.iter().find(|cmd| cmd.action == action) {
            return Some(same_action.clone());
        }
    }
    finishers.into_iter().next()
}

/// Probes legal Skill presses from `start` to collect deduplicated milestone spend counts.
fn probe_candidate_counts(
    start: &Battle<'_>,
    run: &BurstRun,
    budget_rem: &mut u32,
) -> Result<Vec<usize>, BattleError> {
    let actor_id = start.plan.units[run.actor].id.as_str();
    let can_finish_zero = find_finisher_command(start, actor_id, None).is_some();
    let mut probe = start.clone();
    let mut k_max = 0_usize;
    let mut k_free = None;
    let mut k_leave_2 = None;
    let mut k_leave_1 = None;

    for k in 1..=MAX_BURST_PRESSES {
        if *budget_rem == 0
            || probe.outcome != Outcome::Ongoing
            || probe.ordinary_actor != Some(run.actor)
        {
            break;
        }
        let Some(skill_cmd) = find_skill_command(&probe, actor_id, run.skill_target.as_deref())
        else {
            break;
        };
        let had_free = probe
            .mechanics(run.actor)
            .is_some_and(|rules| rules.planner_skill_has_free_resource(&probe, run.actor));
        *budget_rem -= 1;
        probe.apply(&skill_cmd)?;
        k_max = k;
        let has_free = probe
            .mechanics(run.actor)
            .is_some_and(|rules| rules.planner_skill_has_free_resource(&probe, run.actor));
        if had_free && !has_free && k_free.is_none() {
            k_free = Some(k);
        }
        if !has_free {
            if probe.skill_points >= 2 {
                k_leave_2 = Some(k);
            }
            if probe.skill_points >= 1 {
                k_leave_1 = Some(k);
            }
        }
    }

    if k_max <= 1 {
        return Ok(Vec::new());
    }
    let mut counts = Vec::with_capacity(5);
    for candidate in [
        Some(k_max),
        k_leave_1,
        k_leave_2,
        k_free,
        can_finish_zero.then_some(0),
    ]
    .into_iter()
    .flatten()
    {
        if candidate != run.current_k && !counts.contains(&candidate) {
            counts.push(candidate);
        }
    }
    Ok(counts)
}

fn execute_burst_candidate<'a>(
    start: &Battle<'a>,
    run: &BurstRun,
    target_k: usize,
    prefix: &[Command],
    budget_rem: &mut u32,
) -> Result<Option<(Battle<'a>, Vec<Command>)>, BattleError> {
    let actor_id = start.plan.units[run.actor].id.as_str();
    let mut next = start.clone();
    let mut branch = Vec::with_capacity(prefix.len() + target_k + 1);
    branch.extend_from_slice(prefix);

    for _ in 0..target_k {
        if *budget_rem == 0
            || next.outcome != Outcome::Ongoing
            || next.ordinary_actor != Some(run.actor)
        {
            return Ok(None);
        }
        let Some(skill_cmd) = find_skill_command(&next, actor_id, run.skill_target.as_deref())
        else {
            return Ok(None);
        };
        *budget_rem -= 1;
        next.apply(&skill_cmd)?;
        branch.push(skill_cmd);
        if next.outcome == Outcome::Victory {
            return Ok(Some((next, branch)));
        }
    }

    if next.outcome == Outcome::Ongoing && next.ordinary_actor == Some(run.actor) {
        if *budget_rem == 0 {
            return Ok(None);
        }
        let hint = run
            .finisher_hint
            .as_ref()
            .map(|(action, target)| (*action, target.as_deref()));
        let Some(finisher) = find_finisher_command(&next, actor_id, hint) else {
            return Ok(None);
        };
        *budget_rem -= 1;
        next.apply(&finisher)?;
        branch.push(finisher);
    }
    Ok(Some((next, branch)))
}

/// Single-seed LNS pass varying `keeps_turn` Skill burst counts while preserving post-turn suffix.
pub(super) fn run_single_burst_pass(
    start: &Battle<'_>,
    base_commands: &[Command],
    ctx: &RepairCtx<'_>,
    result: &mut VictorySearch,
) -> Result<Option<usize>, BattleError> {
    if base_commands.is_empty() {
        return Ok(None);
    }
    let start_best_av = result.victory.as_ref().map_or(u64::MAX, |v| v.av_micros);
    let states = single_snapshots(start, base_commands, result)?;
    let runs = collect_burst_runs(&states, base_commands);

    for run in runs {
        let mut budget_rem = result.budget.saturating_sub(result.evaluated);
        if budget_rem == 0 {
            break;
        }
        let before = budget_rem;
        let candidates = probe_candidate_counts(&states[run.run_start], &run, &mut budget_rem)?;
        result.evaluated = result.evaluated.saturating_add(before - budget_rem);
        let prefix = &base_commands[..run.run_start];
        let suffix = &base_commands[run.finisher_idx + 1..];

        for target_k in candidates {
            let mut rem = result.budget.saturating_sub(result.evaluated);
            if rem == 0 {
                break;
            }
            let pre = rem;
            let built =
                execute_burst_candidate(&states[run.run_start], &run, target_k, prefix, &mut rem)?;
            result.evaluated = result.evaluated.saturating_add(pre - rem);
            let Some((next, branch_prefix)) = built else {
                continue;
            };
            if next.outcome == Outcome::Victory {
                record_victory(result, next.av_micros, branch_prefix);
            } else if within_av_bound(&next, result) {
                replay_suffix_with_repair(next, &branch_prefix, suffix, ctx, None, result)?;
            }
            if improved_over(result, start_best_av) {
                return Ok(Some(run.run_start));
            }
        }
    }
    Ok(None)
}

/// Multi-seed robust LNS pass varying `keeps_turn` Skill burst counts across the seed ensemble.
pub(super) fn run_robust_burst_pass(
    starts: &[Battle<'_>],
    target: &FocusTarget<'_>,
    state: &mut RobustState,
) -> Result<Option<usize>, BattleError> {
    if target.template.is_empty() || state.budget_rem == 0 {
        return Ok(None);
    }
    let states = robust_snapshots(
        &starts[target.focus_idx],
        target.template,
        &mut state.budget_rem,
    )?;
    let runs = collect_burst_runs(&states, target.template);
    let repair = RepairCtx {
        learned: target.policy,
        fallback_policy: state.best_policy,
        total_hp: state.total_hp,
    };
    let spec = BranchEval {
        starts,
        focus_idx: target.focus_idx,
        focus_bound: target.focus_bound,
        repair: &repair,
        accept_policy: target.accept_policy,
        try_complementary: false,
    };

    for run in runs {
        if state.budget_rem == 0 {
            break;
        }
        let candidates =
            probe_candidate_counts(&states[run.run_start], &run, &mut state.budget_rem)?;
        let prefix = &target.template[..run.run_start];
        let suffix = &target.template[run.finisher_idx + 1..];

        for target_k in candidates {
            if state.budget_rem == 0 {
                break;
            }
            let Some((next, branch_prefix)) = execute_burst_candidate(
                &states[run.run_start],
                &run,
                target_k,
                prefix,
                &mut state.budget_rem,
            )?
            else {
                continue;
            };
            if try_branch_variants(&spec, next, &branch_prefix, suffix, state)? {
                return Ok(Some(run.run_start));
            }
        }
    }
    Ok(None)
}
