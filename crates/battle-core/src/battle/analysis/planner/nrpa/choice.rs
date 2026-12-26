//! Hierarchical two-stage softmax sampling, adaptation, and deterministic selection for NRPA.

use super::{
    super::policy::{ally_index_by_id, planner_action_priority, pruned_actions},
    ActionCode, DecisionContext, FastRng, NRPA_ALPHA, PolicyMap, WEIGHT_CLAMP,
};
use crate::{Action, Battle, Command};

pub(super) const GROUP_TARGET_SENTINEL: u8 = 254;

pub(super) struct ChoiceStep {
    pub(super) codes: Vec<ActionCode>,
    pub(super) priors: Vec<f64>,
    pub(super) chosen: usize,
}

pub(in super::super) struct TraceStep {
    pub(super) group: Option<ChoiceStep>,
    pub(super) target: Option<ChoiceStep>,
}

struct ActionGroup {
    actor: u8,
    action: u8,
    key: ActionCode,
    prior: f64,
    members: Vec<(usize, ActionCode, f64)>,
}

fn group_actions(
    battle: &Battle<'_>,
    decision: &DecisionContext,
    actions: &[Command],
) -> Vec<ActionGroup> {
    let mut groups: Vec<ActionGroup> = Vec::with_capacity(actions.len().min(8));
    for (idx, cmd) in actions.iter().enumerate() {
        let code = decision.encode(battle, cmd);
        let prior = prior_weight(battle, cmd);
        if let Some(group) = groups
            .iter_mut()
            .find(|g| g.actor == code.actor && g.action == code.action)
        {
            if prior > group.prior {
                group.prior = prior;
            }
            group.members.push((idx, code, prior));
        } else {
            let key = ActionCode {
                target: GROUP_TARGET_SENTINEL,
                ..code
            };
            groups.push(ActionGroup {
                actor: code.actor,
                action: code.action,
                key,
                prior,
                members: vec![(idx, code, prior)],
            });
        }
    }
    groups
}

/// Picks the highest-scoring legal action under a learned two-stage canonical-scale NRPA policy.
pub(in super::super) fn pick_policy_action(
    battle: &Battle<'_>,
    policy: &PolicyMap,
) -> Option<Command> {
    let (actions, _) = pruned_actions(battle);
    if actions.is_empty() {
        return None;
    }
    let decision = DecisionContext::from_battle(battle);
    let groups = group_actions(battle, &decision, &actions);

    let mut best_group = 0_usize;
    let mut best_group_score = f64::NEG_INFINITY;
    for (idx, group) in groups.iter().enumerate() {
        let score = group.prior + policy.get(&group.key).copied().unwrap_or(0.0);
        if score > best_group_score {
            best_group_score = score;
            best_group = idx;
        }
    }

    let members = &groups[best_group].members;
    let mut best_action_idx = members[0].0;
    let mut best_member_score = f64::NEG_INFINITY;
    for &(action_idx, code, prior) in members {
        let score = prior + policy.get(&code).copied().unwrap_or(0.0);
        if score > best_member_score {
            best_member_score = score;
            best_action_idx = action_idx;
        }
    }
    Some(actions[best_action_idx].clone())
}

pub(in super::super) fn sample_action(
    battle: &Battle<'_>,
    actions: &[Command],
    policy: &PolicyMap,
    sample_temp: f64,
    rng: &mut FastRng,
    scratch: &mut Vec<f64>,
) -> (usize, TraceStep) {
    let decision = DecisionContext::from_battle(battle);
    let groups = group_actions(battle, &decision, actions);

    let (chosen_group, group_step) = if groups.len() > 1 {
        let mut codes = Vec::with_capacity(groups.len());
        let mut priors = Vec::with_capacity(groups.len());
        scratch.clear();
        for group in &groups {
            let logit =
                (group.prior + policy.get(&group.key).copied().unwrap_or(0.0)) / sample_temp;
            codes.push(group.key);
            priors.push(group.prior);
            scratch.push(logit);
        }
        let picked = softmax_sample(scratch, rng);
        (
            picked,
            Some(ChoiceStep {
                codes,
                priors,
                chosen: picked,
            }),
        )
    } else {
        (0, None)
    };

    let members = &groups[chosen_group].members;
    let (chosen_action, target_step) = if members.len() > 1 {
        let mut codes = Vec::with_capacity(members.len());
        let mut priors = Vec::with_capacity(members.len());
        scratch.clear();
        for &(_, code, prior) in members {
            let logit = (prior + policy.get(&code).copied().unwrap_or(0.0)) / sample_temp;
            codes.push(code);
            priors.push(prior);
            scratch.push(logit);
        }
        let picked = softmax_sample(scratch, rng);
        (
            members[picked].0,
            Some(ChoiceStep {
                codes,
                priors,
                chosen: picked,
            }),
        )
    } else {
        (members[0].0, None)
    };

    (
        chosen_action,
        TraceStep {
            group: group_step,
            target: target_step,
        },
    )
}

fn softmax_sample(logits: &mut [f64], rng: &mut FastRng) -> usize {
    let mut max_logit = f64::NEG_INFINITY;
    for &logit in logits.iter() {
        max_logit = max_logit.max(logit);
    }
    let mut sum = 0.0;
    for logit in logits.iter_mut() {
        let weight = (*logit - max_logit).exp();
        *logit = weight;
        sum += weight;
    }
    let threshold = rng.next_f64() * sum;
    let mut acc = 0.0;
    let mut chosen = logits.len() - 1;
    for (idx, &weight) in logits.iter().enumerate() {
        acc += weight;
        if acc >= threshold {
            chosen = idx;
            break;
        }
    }
    chosen
}

/// Applies canonical-scale (temp = 1.0) snapshot gradient updates across both stages with clamping.
pub(in super::super) fn adapt_policy(
    policy: &mut PolicyMap,
    trace: &[TraceStep],
    logits: &mut Vec<f64>,
    deltas: &mut PolicyMap,
) {
    deltas.clear();
    for step in trace {
        for choice in [step.group.as_ref(), step.target.as_ref()]
            .into_iter()
            .flatten()
        {
            accumulate_choice_deltas(policy, choice, logits, deltas);
        }
    }
    for (code, delta) in deltas.drain() {
        let entry = policy.entry(code).or_insert(0.0);
        *entry = (*entry + delta).clamp(-WEIGHT_CLAMP, WEIGHT_CLAMP);
    }
}

fn accumulate_choice_deltas(
    policy: &PolicyMap,
    step: &ChoiceStep,
    logits: &mut Vec<f64>,
    deltas: &mut PolicyMap,
) {
    logits.clear();
    let mut max_logit = f64::NEG_INFINITY;
    for (&code, &prior) in step.codes.iter().zip(&step.priors) {
        let logit = prior + policy.get(&code).copied().unwrap_or(0.0);
        max_logit = max_logit.max(logit);
        logits.push(logit);
    }
    let mut sum = 0.0;
    for logit in logits.iter_mut() {
        let weight = (*logit - max_logit).exp();
        *logit = weight;
        sum += weight;
    }
    if sum <= 0.0 || !sum.is_finite() {
        return;
    }
    *deltas.entry(step.codes[step.chosen]).or_insert(0.0) += NRPA_ALPHA;
    for (idx, &code) in step.codes.iter().enumerate() {
        *deltas.entry(code).or_insert(0.0) -= NRPA_ALPHA * (logits[idx] / sum);
    }
}

pub(super) fn prior_weight(battle: &Battle<'_>, cmd: &Command) -> f64 {
    let base = match planner_action_priority(battle, cmd) {
        0 => 0.8,
        1 => 0.55,
        2 => 0.35,
        3 => 0.15,
        _ => 0.0,
    };
    if cmd.action == Action::Skill
        && let Some(actor) = ally_index_by_id(battle, &cmd.actor_id)
        && let Some(rules) = battle.mechanics(actor)
        && rules.keeps_turn(Action::Skill)
    {
        let free = rules.planner_skill_has_free_resource(battle, actor);
        let overflow_sp = battle.skill_points >= battle.skill_point_cap()
            && rules.shared_skill_point_cost(battle, actor, Action::Skill) > 0;
        if free || overflow_sp {
            return base + 0.25;
        }
    }
    base
}

#[cfg(test)]
pub(super) fn test_group_probabilities(
    battle: &Battle<'_>,
    actions: &[Command],
    policy: &PolicyMap,
    temp: f64,
) -> Vec<(Action, f64)> {
    let decision = DecisionContext::from_battle(battle);
    let groups = group_actions(battle, &decision, actions);
    let mut logits: Vec<f64> = groups
        .iter()
        .map(|g| (g.prior + policy.get(&g.key).copied().unwrap_or(0.0)) / temp)
        .collect();
    let max_logit = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut sum = 0.0;
    for l in &mut logits {
        *l = (*l - max_logit).exp();
        sum += *l;
    }
    groups
        .iter()
        .zip(logits)
        .map(|(g, w)| (actions[g.members[0].0].action, w / sum))
        .collect()
}
