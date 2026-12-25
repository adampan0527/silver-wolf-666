import { invoke } from '@tauri-apps/api/core';
import { invokeForAccount } from '../relic-export/accounts';
import type { BattleView, Command, Name, PlannedReplay } from './client';

export type EncounterReadiness = {
  ready: boolean;
  unsupported_allies: string[];
  unsupported_enemies: string[];
  empty_ally_team: boolean;
  empty_enemy_formation: boolean;
};

export type OfficialBattleView = BattleView & {
  seed: number;
  can_undo: boolean;
  legal_actions: Command[];
  enhanced_legal_actions?: boolean[];
};

export type VictorySolution = {
  av_micros: number;
  commands: Command[];
};

export type RobustVictorySearch = {
  exact: boolean;
  evaluated: number;
  budget: number;
  sample_count: number;
  win_count: number;
  mean_av_micros: number | null;
  min_av_micros: number | null;
  max_av_micros: number | null;
  representative_seed: number;
  victory: VictorySolution | null;
};

export type OfficialPlanResult = {
  result: RobustVictorySearch;
  names: Name[];
  replay: PlannedReplay | null;
};

export type PresetEnemySlot = {
  enemy_id: string;
  name?: string;
  level: number;
  hp?: number;
  attack?: number;
  defense?: number;
};

export type EnemySource =
  | { kind: 'custom'; formation_id: number }
  | { kind: 'preset'; waves: PresetEnemySlot[][]; buff_ids?: number[] };

export const officialBattle = {
  check: (teamId: string, enemySource: EnemySource) =>
    invokeForAccount<EncounterReadiness>('official_battle_check', {
      teamId,
      enemySource,
    }),
  plan: (teamId: string, enemySource: EnemySource) =>
    invokeForAccount<OfficialPlanResult>('official_battle_plan', {
      teamId,
      enemySource,
    }),
  start: (teamId: string, enemySource: EnemySource) =>
    invokeForAccount<OfficialBattleView>('official_battle_start', {
      teamId,
      enemySource,
    }),
  command: (sessionId: number, command: Command) =>
    invoke<OfficialBattleView>('official_battle_command', {
      sessionId,
      command,
    }),
  undo: (sessionId: number) =>
    invoke<OfficialBattleView>('official_battle_undo', { sessionId }),
};
