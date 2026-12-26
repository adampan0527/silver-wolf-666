//! Evaluates "+1 gold" upgrades (eidolon +1 or signature light cone) via parallel robust DPR search.

use std::{
    collections::BTreeMap,
    num::NonZeroU32,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use serde::Serialize;
use silver_wolf_666_battle_core::{Command, OfficialCharacter, OfficialEquipment};
use silver_wolf_666_profiles::{Catalog, FrozenCharacter, signature_light_cone_id};

#[cfg(test)]
use crate::character_archive::run_dpr_scenarios;
use crate::{
    character_archive::{CharacterArchive, Error, TeamDprScenarioResult},
    dpr_planner::{DPR_SCENARIO_SPECS, run_planned_dpr_scenario},
};

#[derive(Serialize)]
pub struct NextGoldOption {
    pub id: String,
    pub slot_index: usize,
    pub character_id: String,
    pub character_name: String,
    pub kind: &'static str,
    pub tab_label: String,
    pub detail: String,
    pub unavailable_reason: Option<String>,
    pub scenarios: Vec<TeamDprScenarioResult>,
}

#[derive(Serialize)]
pub struct TeamNextGoldDpr {
    pub seed: u32,
    pub options: Vec<NextGoldOption>,
}

pub(crate) struct PreparedNextGoldOption {
    id: String,
    slot_index: usize,
    character_id: String,
    character_name: String,
    kind: &'static str,
    tab_label: String,
    detail: String,
    unavailable_reason: Option<String>,
    team: Option<(Vec<OfficialCharacter>, Vec<OfficialEquipment>)>,
}

pub(crate) struct PreparedNextGoldPlan {
    options: Vec<PreparedNextGoldOption>,
}

struct NextGoldJob {
    option_idx: usize,
    scenario_idx: usize,
    characters: Vec<OfficialCharacter>,
    equipment: Vec<OfficialEquipment>,
}

impl CharacterArchive {
    pub(crate) fn prepare_next_gold_plan(
        &self,
        team_id: &str,
    ) -> Result<PreparedNextGoldPlan, Error> {
        let team = self.archive().freeze_team(team_id)?;
        let catalog = self.archive().catalog();
        let mut base_characters = Vec::with_capacity(team.members.len());
        let mut base_equipment = Vec::with_capacity(team.members.len());
        let mut names = Vec::with_capacity(team.members.len());

        for member in &team.members {
            let entry = catalog.character(&member.character_form_id)?;
            let Some(character) = catalog.dpr_character(member)? else {
                return Ok(PreparedNextGoldPlan {
                    options: Vec::new(),
                });
            };
            names.push(entry.name.clone());
            base_characters.push(character);
            base_equipment.push(catalog.dpr_equipment(member)?);
        }

        let mut options = Vec::with_capacity(team.members.len() * 2);
        for (slot_index, member) in team.members.iter().enumerate() {
            let name = &names[slot_index];
            options.push(prepare_eidolon_option(
                catalog,
                member,
                slot_index,
                name,
                &base_characters,
                &base_equipment,
            )?);
            options.push(prepare_light_cone_option(
                catalog,
                member,
                slot_index,
                name,
                &base_characters,
                &base_equipment,
            )?);
        }
        Ok(PreparedNextGoldPlan { options })
    }

    #[cfg(test)]
    pub fn dpr_next_gold_plan(
        &self,
        team_id: &str,
        budget: NonZeroU32,
        baseline_templates: Option<&BTreeMap<String, Vec<Command>>>,
    ) -> Result<TeamNextGoldDpr, Error> {
        let prepared = self.prepare_next_gold_plan(team_id)?;
        run_next_gold_jobs_parallel(prepared, budget, baseline_templates)
    }

    #[cfg(test)]
    pub fn dpr_next_gold_with_seed(
        &self,
        team_id: &str,
        seed: u32,
    ) -> Result<TeamNextGoldDpr, Error> {
        let prepared = self.prepare_next_gold_plan(team_id)?;
        let mut options = Vec::with_capacity(prepared.options.len());
        for opt in prepared.options {
            let scenarios = match opt.team {
                Some((chars, eq)) => run_dpr_scenarios(&chars, &eq, seed)?,
                None => Vec::new(),
            };
            options.push(NextGoldOption {
                id: opt.id,
                slot_index: opt.slot_index,
                character_id: opt.character_id,
                character_name: opt.character_name,
                kind: opt.kind,
                tab_label: opt.tab_label,
                detail: opt.detail,
                unavailable_reason: opt.unavailable_reason,
                scenarios,
            });
        }
        Ok(TeamNextGoldDpr { seed, options })
    }
}

pub(crate) fn run_next_gold_jobs_parallel(
    prepared: PreparedNextGoldPlan,
    budget: NonZeroU32,
    baseline_templates: Option<&BTreeMap<String, Vec<Command>>>,
) -> Result<TeamNextGoldDpr, Error> {
    let mut jobs = Vec::new();
    let mut option_shells = Vec::with_capacity(prepared.options.len());
    for (option_idx, opt) in prepared.options.into_iter().enumerate() {
        if let Some((characters, equipment)) = opt.team {
            for scenario_idx in 0..DPR_SCENARIO_SPECS.len() {
                jobs.push(NextGoldJob {
                    option_idx,
                    scenario_idx,
                    characters: characters.clone(),
                    equipment: equipment.clone(),
                });
            }
        }
        option_shells.push(NextGoldOption {
            id: opt.id,
            slot_index: opt.slot_index,
            character_id: opt.character_id,
            character_name: opt.character_name,
            kind: opt.kind,
            tab_label: opt.tab_label,
            detail: opt.detail,
            unavailable_reason: opt.unavailable_reason,
            scenarios: Vec::new(),
        });
    }

    let job_count = jobs.len();
    let workers = thread::available_parallelism()
        .map(|n| n.get().clamp(1, job_count.max(1)))
        .unwrap_or(1);
    let next_job = AtomicUsize::new(0);
    let completed: Vec<Result<(usize, usize, TeamDprScenarioResult), Error>> =
        thread::scope(|scope| {
            let jobs_ref = &jobs;
            let next_ref = &next_job;
            let handles: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                            if idx >= jobs_ref.len() {
                                break;
                            }
                            let job = &jobs_ref[idx];
                            let spec = &DPR_SCENARIO_SPECS[job.scenario_idx];
                            let hint = baseline_templates
                                .and_then(|map| map.get(spec.id))
                                .map(Vec::as_slice);
                            let res = run_planned_dpr_scenario(
                                &job.characters,
                                &job.equipment,
                                spec,
                                budget,
                                Some(1),
                                hint,
                            )
                            .map(|scenario| (job.option_idx, job.scenario_idx, scenario));
                            local.push(res);
                        }
                        local
                    })
                })
                .collect();
            let mut merged = Vec::with_capacity(job_count);
            for handle in handles {
                merged.extend(handle.join().expect("next-gold DPR worker panicked"));
            }
            merged
        });

    let mut per_option: Vec<[Option<TeamDprScenarioResult>; 3]> = (0..option_shells.len())
        .map(|_| [None, None, None])
        .collect();
    for item in completed {
        let (option_idx, scenario_idx, scenario) = item?;
        per_option[option_idx][scenario_idx] = Some(scenario);
    }

    let mut seed = 101;
    for (shell, slots) in option_shells.iter_mut().zip(per_option) {
        for slot in slots.into_iter().flatten() {
            if shell.scenarios.len() == 1
                && let Some(search) = &slot.search
            {
                seed = search.representative_seed;
            }
            shell.scenarios.push(slot);
        }
    }

    Ok(TeamNextGoldDpr {
        seed,
        options: option_shells,
    })
}

fn prepare_eidolon_option(
    catalog: &Catalog,
    member: &FrozenCharacter,
    slot_index: usize,
    name: &str,
    base_characters: &[OfficialCharacter],
    base_equipment: &[OfficialEquipment],
) -> Result<PreparedNextGoldOption, Error> {
    let current = member.loadout.config.eidolon;
    let id = format!("{}:eidolon", member.character_form_id);
    if current >= 6 {
        return Ok(PreparedNextGoldOption {
            id,
            slot_index,
            character_id: member.character_form_id.clone(),
            character_name: name.to_string(),
            kind: "eidolon",
            tab_label: format!("{name} 满魂"),
            detail: format!("{name} 已满星魂（6魂）"),
            unavailable_reason: Some("该角色已满星魂（6魂），无法继续提升星魂。".to_string()),
            team: None,
        });
    }

    let next = current + 1;
    let mut upgraded = member.clone();
    upgraded.loadout.config.eidolon = next;
    let Some(character) = catalog.dpr_character(&upgraded)? else {
        return Ok(PreparedNextGoldOption {
            id,
            slot_index,
            character_id: member.character_form_id.clone(),
            character_name: name.to_string(),
            kind: "eidolon",
            tab_label: format!("{name} {next}魂"),
            detail: format!("{name} {current}魂 → {next}魂"),
            unavailable_reason: Some("当前配置不支持计算该星魂升级。".to_string()),
            team: None,
        });
    };
    let mut characters = base_characters.to_vec();
    characters[slot_index] = character;
    Ok(PreparedNextGoldOption {
        id,
        slot_index,
        character_id: member.character_form_id.clone(),
        character_name: name.to_string(),
        kind: "eidolon",
        tab_label: format!("{name} {next}魂"),
        detail: format!("{name} {current}魂 → {next}魂"),
        unavailable_reason: None,
        team: Some((characters, base_equipment.to_vec())),
    })
}

fn prepare_light_cone_option(
    catalog: &Catalog,
    member: &FrozenCharacter,
    slot_index: usize,
    name: &str,
    base_characters: &[OfficialCharacter],
    base_equipment: &[OfficialEquipment],
) -> Result<PreparedNextGoldOption, Error> {
    let id = format!("{}:light_cone", member.character_form_id);
    let Some(sig_id) = signature_light_cone_id(&member.character_form_id) else {
        return Ok(PreparedNextGoldOption {
            id,
            slot_index,
            character_id: member.character_form_id.clone(),
            character_name: name.to_string(),
            kind: "light_cone",
            tab_label: format!("{name} 专武"),
            detail: format!("{name} 无专属五星光锥"),
            unavailable_reason: Some("该角色没有专属五星光锥。".to_string()),
            team: None,
        });
    };

    let sig_name = &catalog.light_cone(sig_id)?.name;
    let mut upgraded = member.clone();
    let (tab_label, detail) = match &member.loadout.config.light_cone {
        Some(cone) if cone.data_id == sig_id => {
            if cone.superimposition >= 5 {
                return Ok(PreparedNextGoldOption {
                    id,
                    slot_index,
                    character_id: member.character_form_id.clone(),
                    character_name: name.to_string(),
                    kind: "light_cone",
                    tab_label: format!("{name} 满叠专武"),
                    detail: format!("{name} 专武「{sig_name}」已满叠影（5叠）"),
                    unavailable_reason: Some(
                        "该角色专武已满叠影（5叠），无法继续叠影。".to_string(),
                    ),
                    team: None,
                });
            }
            let current = cone.superimposition;
            let next = current + 1;
            let mut next_cone = cone.clone();
            next_cone.superimposition = next;
            upgraded.loadout.config.light_cone = Some(next_cone);
            (
                format!("{name} 专武{next}叠"),
                format!("{name} 专武「{sig_name}」叠影{current} → 叠影{next}"),
            )
        }
        _ => {
            upgraded.loadout.config.light_cone = Some(catalog.default_light_cone(sig_id)?);
            (
                format!("{name} 专武"),
                format!("{name} 装备专武「{sig_name}」（叠影1）"),
            )
        }
    };

    let Some(character) = catalog.dpr_character(&upgraded)? else {
        return Ok(PreparedNextGoldOption {
            id,
            slot_index,
            character_id: member.character_form_id.clone(),
            character_name: name.to_string(),
            kind: "light_cone",
            tab_label,
            detail,
            unavailable_reason: Some("当前配置不支持计算该专武升级。".to_string()),
            team: None,
        });
    };
    let upgraded_equipment = catalog.dpr_equipment(&upgraded)?;
    let mut characters = base_characters.to_vec();
    let mut equipment = base_equipment.to_vec();
    characters[slot_index] = character;
    equipment[slot_index] = upgraded_equipment;
    Ok(PreparedNextGoldOption {
        id,
        slot_index,
        character_id: member.character_form_id.clone(),
        character_name: name.to_string(),
        kind: "light_cone",
        tab_label,
        detail,
        unavailable_reason: None,
        team: Some((characters, equipment)),
    })
}
