//! Multi-seed robust DPR rotation planning and replay assembly for the desktop DPR calculator.

use std::{collections::BTreeMap, num::NonZeroU32};

use serde::Serialize;
use silver_wolf_666_battle_core::{
    Command, DprPolicy, DprSearchOptions, OfficialCharacter, OfficialEquipment, PreparedBattle,
    STANDARD_DPR_SCENARIO, plan_robust_dpr_rotation_with_options,
};

use crate::{
    character_archive::{CharacterArchive, Error, TeamDprReadiness, TeamDprScenarioResult},
    workbench::build_planned_replay,
};

pub(crate) const DPR_PLAN_BUDGET: NonZeroU32 = NonZeroU32::new(48_000).unwrap();
pub(crate) const NEXT_GOLD_DPR_BUDGET: NonZeroU32 = DPR_PLAN_BUDGET;

pub(crate) type DprScenarioHint = (Vec<Command>, DprPolicy);
pub(crate) type DprHintMap = BTreeMap<String, DprScenarioHint>;

pub(crate) struct DprScenarioSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub toughness: &'static [u16],
}

pub(crate) const DPR_SCENARIO_SPECS: [DprScenarioSpec; 3] = [
    DprScenarioSpec {
        id: "single",
        label: "单目标",
        toughness: &[120],
    },
    DprScenarioSpec {
        id: "three",
        label: "3目标",
        toughness: &[30, 120, 30],
    },
    DprScenarioSpec {
        id: "five",
        label: "5目标",
        toughness: &[30, 30, 120, 30, 30],
    },
];

#[derive(Clone, Serialize)]
pub struct DprScenarioSearch {
    pub evaluated: u32,
    pub budget: u32,
    pub sample_count: u32,
    pub mean_total_damage: u64,
    pub mean_dpr: f64,
    pub min_total_damage: u64,
    pub max_total_damage: u64,
    pub representative_seed: u32,
}

pub(crate) fn run_planned_dpr_scenario(
    characters: &[OfficialCharacter],
    equipment: &[OfficialEquipment],
    spec: &DprScenarioSpec,
    budget: NonZeroU32,
    max_threads: Option<usize>,
    hint: Option<(&[Command], &DprPolicy)>,
) -> Result<(TeamDprScenarioResult, DprPolicy), Error> {
    let scenario = STANDARD_DPR_SCENARIO;
    let plan = PreparedBattle::official_dpr_with_equipment(characters, equipment, 0, 3)?;
    let (seed_template, seed_policy) = match hint {
        Some((cmds, policy)) => (Some(cmds), Some(policy)),
        None => (None, None),
    };
    let planned = plan_robust_dpr_rotation_with_options(
        &plan,
        spec.toughness,
        scenario.cycles,
        DprSearchOptions {
            budget,
            max_threads,
            seed_template,
            seed_policy,
        },
    )?;
    let replay_plan = plan
        .with_dummies(spec.toughness)?
        .with_seed(planned.representative_seed);
    let replay = build_planned_replay(&replay_plan, &planned.commands)?;
    let search = DprScenarioSearch {
        evaluated: planned.evaluated,
        budget: planned.budget,
        sample_count: planned.sample_count,
        mean_total_damage: planned.mean_total_damage,
        mean_dpr: planned.mean_dpr,
        min_total_damage: planned.min_total_damage,
        max_total_damage: planned.max_total_damage,
        representative_seed: planned.representative_seed,
    };
    let scenario_result = TeamDprScenarioResult {
        id: spec.id,
        label: spec.label,
        target_count: spec.toughness.len(),
        toughness: spec.toughness.to_vec(),
        result: planned.result,
        search: Some(search),
        commands: Some(planned.commands),
        replay: Some(replay),
    };
    Ok((scenario_result, planned.learned_policy))
}

pub(crate) fn run_planned_dpr_scenarios(
    characters: &[OfficialCharacter],
    equipment: &[OfficialEquipment],
    budget: NonZeroU32,
    max_threads: Option<usize>,
    hints: Option<&DprHintMap>,
) -> Result<(Vec<TeamDprScenarioResult>, DprHintMap), Error> {
    let mut results = Vec::with_capacity(DPR_SCENARIO_SPECS.len());
    let mut out_hints = BTreeMap::new();
    for spec in &DPR_SCENARIO_SPECS {
        let hint = hints
            .and_then(|map| map.get(spec.id))
            .map(|(cmds, pol)| (cmds.as_slice(), pol));
        let (scenario, policy) =
            run_planned_dpr_scenario(characters, equipment, spec, budget, max_threads, hint)?;
        if let Some(cmds) = scenario.commands.as_ref() {
            out_hints.insert(spec.id.to_owned(), (cmds.clone(), policy));
        }
        results.push(scenario);
    }
    Ok((results, out_hints))
}

pub(crate) fn build_dpr_readiness_from_scenarios(
    unsupported_characters: Vec<String>,
    scenarios: Vec<TeamDprScenarioResult>,
) -> TeamDprReadiness {
    let three = scenarios.iter().find(|entry| entry.id == "three");
    let seed = three
        .and_then(|entry| entry.search.as_ref().map(|s| s.representative_seed))
        .unwrap_or(101);
    let result = three.map(|entry| entry.result.clone());
    TeamDprReadiness {
        seed,
        scenario: STANDARD_DPR_SCENARIO,
        unsupported_characters,
        result,
        scenarios,
    }
}

impl CharacterArchive {
    #[cfg(test)]
    pub fn dpr_plan_with_budget(
        &self,
        team_id: &str,
        budget: NonZeroU32,
    ) -> Result<TeamDprReadiness, Error> {
        let (readiness, _) = self.dpr_plan_with_budget_and_hints(team_id, budget)?;
        Ok(readiness)
    }

    #[cfg(test)]
    pub(crate) fn dpr_plan_with_budget_and_hints(
        &self,
        team_id: &str,
        budget: NonZeroU32,
    ) -> Result<(TeamDprReadiness, DprHintMap), Error> {
        let resolved = self.official_team(team_id)?;
        if !resolved.unsupported_characters.is_empty() {
            return Ok((
                build_dpr_readiness_from_scenarios(resolved.unsupported_characters, Vec::new()),
                BTreeMap::new(),
            ));
        }
        let (scenarios, hints) = run_planned_dpr_scenarios(
            &resolved.characters,
            &resolved.equipment,
            budget,
            None,
            None,
        )?;
        Ok((
            build_dpr_readiness_from_scenarios(Vec::new(), scenarios),
            hints,
        ))
    }
}
