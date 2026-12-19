//! Unit tests for the smart battle rotation planner v3.

use std::num::NonZeroU32;

use super::{
    eval::{EvalScore, remaining_enemy_hp},
    lns::{test_find_deferred_command, test_replay_suffix},
    nrpa::{self, PolicyMap},
    plan_smart_rotation,
    policy::{RolloutPolicy, pruned_actions, rollout_with_policy, should_hold_ult_unbroken},
};
use crate::{Action, Battle, Command, LogMode, Outcome, PreparedBattle, Session, VictorySearch};

const EXAMPLE_SESSION: &str =
    include_str!("../../../../../../contracts/battle-session.v1.example.json");

#[test]
fn plans_replayable_victory_for_example_encounter() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let search = plan_smart_rotation(&plan, NonZeroU32::new(600).unwrap()).unwrap();
    let victory = search
        .victory
        .expect("expected a winning rotation for example encounter");
    assert!(search.evaluated <= search.budget);
    let replayed = Battle::replay(&plan, &victory.commands, LogMode::Detailed).unwrap();
    assert_eq!(replayed.outcome(), Outcome::Victory);
    assert_eq!(replayed.snapshot().av_micros, victory.av_micros);
}

#[test]
fn planner_matches_or_beats_greedy_baseline_within_budget() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let start = Battle::start(&plan, LogMode::Off);
    let total_hp = remaining_enemy_hp(&start);
    let mut greedy = VictorySearch {
        exact: false,
        evaluated: 0,
        budget: 600,
        victory: None,
    };
    rollout_with_policy(
        start,
        &[],
        RolloutPolicy::GreedyLowHp,
        total_hp,
        &mut greedy,
        false,
    )
    .unwrap();
    let greedy_av = greedy
        .victory
        .expect("greedy baseline should win")
        .av_micros;

    let search = plan_smart_rotation(&plan, NonZeroU32::new(600).unwrap()).unwrap();
    let best_av = search.victory.expect("planner should win").av_micros;
    assert!(best_av <= greedy_av);
    assert!(search.evaluated <= search.budget);
}

#[test]
fn prunes_non_strategic_enemy_targets_when_five_enemies_alive() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let mut input = session.input.clone();
    let template = input.waves[0][0].clone();
    input.waves = vec![
        (0..5)
            .map(|i| {
                let mut enemy = template.clone();
                enemy.unit_id = format!("enemy_{i}");
                enemy
            })
            .collect(),
    ];
    let plan = PreparedBattle::new(&input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    let (pruned, did_prune) = pruned_actions(&battle);
    let legal = battle.legal_actions();
    assert!(did_prune);
    assert!(pruned.len() < legal.len());
    assert!(!pruned.is_empty());
}

#[test]
fn eval_score_ranks_victory_before_complete_before_aborted_and_penalizes_defeat() {
    let victory = EvalScore::victory(150_000_000);
    let survived_non_victory = EvalScore {
        rank: 1,
        victory_av: u64::MAX,
        adjusted_hp: 1_000,
        remaining_toughness: 100,
    };
    let defeated_non_victory = EvalScore {
        rank: 1,
        victory_av: u64::MAX,
        adjusted_hp: 1_000 + 5_000,
        remaining_toughness: 100,
    };
    let aborted = EvalScore::aborted(0, 0);
    assert!(victory.key() < survived_non_victory.key());
    assert!(survived_non_victory.key() < defeated_non_victory.key());
    assert!(defeated_non_victory.key() < aborted.key());
    assert!(aborted.key() < EvalScore::worst().key());
    assert!(victory.is_complete());
    assert!(survived_non_victory.is_complete());
    assert!(!aborted.is_complete());
}

#[test]
fn remaining_enemy_hp_excludes_memosprites_and_dormant_future_summons() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    let hp = remaining_enemy_hp(&battle);
    let expected: u64 = battle
        .enemies()
        .map(|u| u64::from(battle.units[u].hp))
        .sum();
    assert_eq!(hp, expected);
}

#[test]
fn nrpa_parallel_is_deterministic_and_respects_small_and_large_budgets() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let start = Battle::start(&plan, LogMode::Off);
    let total_hp = remaining_enemy_hp(&start);

    let small_a = nrpa::run_parallel_nrpa(&start, 500, u64::MAX, total_hp).unwrap();
    let small_b = nrpa::run_parallel_nrpa(&start, 500, u64::MAX, total_hp).unwrap();
    assert!(small_a.evaluated <= 500);
    assert_eq!(small_a.score, small_b.score);
    assert_eq!(small_a.commands.len(), small_b.commands.len());

    let large_a = nrpa::run_parallel_nrpa(&start, 8_500, u64::MAX, total_hp).unwrap();
    let large_b = nrpa::run_parallel_nrpa(&start, 8_500, u64::MAX, total_hp).unwrap();
    assert!(large_a.evaluated <= 8_500);
    assert_eq!(large_a.score, large_b.score);
    assert_eq!(large_a.commands.len(), large_b.commands.len());
}

#[test]
fn adapt_policy_uses_snapshot_and_clamps_weights() {
    let a = nrpa::test_action_code(0, 0, 1);
    let b = nrpa::test_action_code(1, 0, 1);
    let mut policy = PolicyMap::new();
    // Single snapshot call with two identical steps must double the exact step-1 delta (0.75).
    nrpa::test_adapt_snapshot_and_export(&mut policy, vec![a, b], vec![0.0, 0.0], 0);
    let first_a = policy.get(&a).copied().unwrap_or(0.0);
    assert!((first_a - 0.75).abs() < 1e-9);
    for _ in 0..20 {
        nrpa::test_adapt_snapshot_and_export(&mut policy, vec![a, b], vec![0.0, 0.0], 0);
    }
    let wa = policy.get(&a).copied().unwrap_or(0.0);
    let wb = policy.get(&b).copied().unwrap_or(0.0);
    assert!(wa > 0.0 && wa <= 5.0);
    assert!((-5.0..0.0).contains(&wb));
    assert!((wa + wb).abs() < 1e-9);
}

#[test]
fn pruned_actions_keeps_symmetric_blast_center_and_weakness_or_marked_targets() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let mut input = session.input.clone();
    let template = input.waves[0][0].clone();
    input.waves = vec![
        (0..5)
            .map(|i| {
                let mut enemy = template.clone();
                enemy.unit_id = format!("enemy_{i}");
                enemy
            })
            .collect(),
    ];
    let plan = PreparedBattle::new(&input).unwrap();
    let mut battle = Battle::start(&plan, LogMode::Off);
    // Mark slot 3 with a unique debuff/mark so it cannot be pruned as identical to slot 0/1/4.
    let marked = battle.enemies().start + 3;
    battle.units[marked].crimson_knots = 3;
    let (pruned, _) = pruned_actions(&battle);
    let keeps_marked = pruned
        .iter()
        .any(|cmd| cmd.target_id.as_deref() == Some("enemy_3"));
    assert!(keeps_marked);
}

#[test]
fn hold_ult_unbroken_exempts_non_damaging_or_non_ult_actions() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    for cmd in battle.legal_actions() {
        if cmd.action != Action::Ultimate && cmd.action != Action::EnhancedUltimate {
            assert!(!should_hold_ult_unbroken(&battle, &cmd, 0));
        }
        assert!(!should_hold_ult_unbroken(&battle, &cmd, 2));
    }
}

#[test]
fn suffix_repair_replays_across_shifted_decision_index_and_handles_dead_target_fallback() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    let legal = battle.legal_actions();
    let first = legal[0].clone();
    let shifted_suffix = vec![Command {
        decision_index: 99,
        actor_id: first.actor_id.clone(),
        action: first.action,
        target_id: first.target_id.clone(),
    }];
    let mut search = VictorySearch {
        exact: false,
        evaluated: 0,
        budget: 200,
        victory: None,
    };
    test_replay_suffix(battle.clone(), &[], &shifted_suffix, &mut search).unwrap();
    assert!(search.evaluated > 0);
    assert!(search.evaluated <= search.budget);

    let fallback = test_find_deferred_command(
        &battle,
        &legal,
        &first.actor_id,
        first.action,
        Some("dead_enemy_id"),
    );
    assert!(fallback.is_some());
    assert_eq!(fallback.unwrap().action, first.action);
}

#[test]
fn nrpa_adapts_policy_from_av_bound_pruned_playouts_but_not_budget_aborts() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let start = Battle::start(&plan, LogMode::Off);
    let total_hp = remaining_enemy_hp(&start);

    let av_pruned =
        nrpa::run_parallel_nrpa(&start, 500, start.av_micros.saturating_add(1), total_hp).unwrap();
    assert_eq!(av_pruned.score.rank, 1);
    assert!(!av_pruned.policy.is_empty());

    let budget_aborted = nrpa::run_parallel_nrpa(&start, 1, u64::MAX, total_hp).unwrap();
    assert_eq!(budget_aborted.score.rank, 2);
    assert!(budget_aborted.policy.is_empty());
}

#[test]
fn robust_planner_is_completely_independent_of_input_seed() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let budget = NonZeroU32::new(1_200).unwrap();

    let r1 = super::plan_robust_rotation(&plan.with_seed(1), budget).unwrap();
    let r2 = super::plan_robust_rotation(&plan.with_seed(42), budget).unwrap();
    let r3 = super::plan_robust_rotation(&plan.with_seed(99_999), budget).unwrap();

    assert_eq!(r1.sample_count, 3);
    assert_eq!(r1.win_count, r2.win_count);
    assert_eq!(r1.win_count, r3.win_count);
    assert_eq!(r1.mean_av_micros, r2.mean_av_micros);
    assert_eq!(r1.mean_av_micros, r3.mean_av_micros);
    assert_eq!(r1.min_av_micros, r2.min_av_micros);
    assert_eq!(r1.max_av_micros, r2.max_av_micros);
    assert_eq!(r1.representative_seed, r2.representative_seed);
    assert_eq!(r1.evaluated, r2.evaluated);
    assert!(r1.evaluated <= r1.budget);

    let v1 = r1.victory.expect("expected winning robust rotation");
    let v2 = r2.victory.expect("expected winning robust rotation");
    assert_eq!(v1.av_micros, v2.av_micros);
    assert_eq!(v1.commands.len(), v2.commands.len());
    let rep_plan = plan.with_seed(r1.representative_seed);
    let replayed = Battle::replay(&rep_plan, &v1.commands, LogMode::Detailed).unwrap();
    assert_eq!(replayed.outcome(), Outcome::Victory);
    assert_eq!(replayed.snapshot().av_micros, v1.av_micros);
}
