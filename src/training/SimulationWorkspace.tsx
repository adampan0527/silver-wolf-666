import { useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { CharacterPortrait } from '../characters/CharacterCard';
import type { Catalog } from '../characters/client';
import type { EnemyFormation } from '../team/enemyFormationClient';
import type { FormationSide } from '../team/TeamWorkspace';
import { BattlePanel } from './Battle';
import { describeError } from './client';
import type { Command } from './client';
import { buildCustomEncounter } from './endgameData';
import type { SelectedEnemyEncounter } from './endgameData';
import { EnemySelectionDialog } from './EnemySelectionDialog';
import { EnemyUnitChip } from './EnemyUnitStrip';
import { MatchLaunch } from './MatchLaunch';
import { officialBattle } from './officialClient';
import type {
  EncounterReadiness,
  OfficialBattleView,
  OfficialPlanResult,
} from './officialClient';
import { PlanResultView } from './PlanResultView';

const tabs = [
  { id: 'match', name: '选队' },
  { id: 'history', name: '战斗记录' },
] as const;

export type SimulationTab = (typeof tabs)[number]['id'];

export default function SimulationWorkspace({
  catalog,
  catalogLoading,
  accountRevision,
  formations,
  formationIssue,
  tab,
  onTabChange,
  onEdit,
  history,
}: {
  catalog?: Catalog;
  catalogLoading: boolean;
  accountRevision: number;
  formations?: EnemyFormation[];
  formationIssue: string;
  tab: SimulationTab;
  onTabChange: (tab: SimulationTab) => void;
  onEdit: (side: FormationSide) => void;
  history: ReactNode;
}) {
  return (
    <section
      className="simulation-workspace"
      aria-labelledby="simulation-title"
    >
      <div className="panel">
        <h2 id="simulation-title">智能排轴</h2>
        <div className="workspace-tabs" role="group" aria-label="智能排轴视图">
          {tabs.map(({ id, name }) => (
            <button
              className="choice"
              key={id}
              type="button"
              aria-pressed={tab === id}
              onClick={() => onTabChange(id)}
            >
              {name}
            </button>
          ))}
        </div>
      </div>
      <div hidden={tab !== 'match'}>
        <MatchSelection
          key={accountRevision}
          catalog={catalog}
          catalogLoading={catalogLoading}
          formations={formations}
          formationIssue={formationIssue}
          onEdit={onEdit}
        />
      </div>
      <div hidden={tab !== 'history'}>{history}</div>
    </section>
  );
}

function MatchSelection({
  catalog,
  catalogLoading,
  formations,
  formationIssue,
  onEdit,
}: {
  catalog?: Catalog;
  catalogLoading: boolean;
  formations?: EnemyFormation[];
  formationIssue: string;
  onEdit: (side: FormationSide) => void;
}) {
  const [allyId, setAllyId] = useState('');
  const [selectedEnemy, setSelectedEnemy] = useState<SelectedEnemyEncounter>();
  const [enemyDialogOpen, setEnemyDialogOpen] = useState(false);
  const [readiness, setReadiness] = useState<EncounterReadiness>();
  const [checking, setChecking] = useState(false);
  const [checkIssue, setCheckIssue] = useState('');
  const [battle, setBattle] = useState<OfficialBattleView>();
  const [plan, setPlan] = useState<OfficialPlanResult>();
  const [busy, setBusy] = useState(false);
  const [planning, setPlanning] = useState(false);
  const [actionError, setActionError] = useState('');
  const checkRequest = useRef(0);

  const ally = catalog?.teams.find((team) => team.id === allyId);
  const activeEnemy = useMemo(() => {
    if (selectedEnemy?.source.kind !== 'custom') return selectedEnemy;
    const formationId = selectedEnemy.source.formation_id;
    const found = formations?.find((formation) => formation.id === formationId);
    return found ? buildCustomEncounter(found) : undefined;
  }, [selectedEnemy, formations]);
  const allies = ally?.slots.flatMap((id, position) => {
    if (!id) return [];
    const character = catalog?.characters.find((entry) => entry.id === id);
    return [{ position, name: character?.name ?? id, character }];
  });

  useEffect(() => {
    const request = ++checkRequest.current;
    setReadiness(undefined);
    setCheckIssue('');
    if (!ally || !activeEnemy) {
      setChecking(false);
      return;
    }
    setChecking(true);
    void officialBattle
      .check(ally.id, activeEnemy.source)
      .then((result) => {
        if (request === checkRequest.current) setReadiness(result);
      })
      .catch((error) => {
        if (request === checkRequest.current)
          setCheckIssue(describeError(error));
      })
      .finally(() => {
        if (request === checkRequest.current) setChecking(false);
      });
  }, [ally, activeEnemy]);

  const enemyAvatars = activeEnemy?.avatars ?? {};

  async function startPlan() {
    if (!ally || !activeEnemy) return;
    setPlanning(true);
    setActionError('');
    try {
      const planned = await officialBattle.plan(ally.id, activeEnemy.source);
      setPlan(planned);
    } catch (error) {
      setActionError(describeError(error));
    } finally {
      setPlanning(false);
    }
  }

  async function startBattle() {
    if (!ally || !activeEnemy) return;
    setBusy(true);
    setActionError('');
    try {
      const started = await officialBattle.start(ally.id, activeEnemy.source);
      setBattle(started);
    } catch (error) {
      setActionError(describeError(error));
    } finally {
      setBusy(false);
    }
  }

  async function submitCommand(command: Command) {
    if (!battle) return;
    setBusy(true);
    setActionError('');
    try {
      setBattle(await officialBattle.command(battle.id, command));
    } catch (error) {
      setActionError(describeError(error));
    } finally {
      setBusy(false);
    }
  }

  async function undoCommand() {
    if (!battle) return;
    setBusy(true);
    setActionError('');
    try {
      setBattle(await officialBattle.undo(battle.id));
    } catch (error) {
      setActionError(describeError(error));
    } finally {
      setBusy(false);
    }
  }

  if (plan) {
    return (
      <PlanResultView
        plan={plan}
        profiles={catalog?.characters ?? []}
        enemyAvatars={enemyAvatars}
        busy={planning}
        onReplan={() => void startPlan()}
        onReset={() => {
          setPlan(undefined);
          setActionError('');
        }}
      />
    );
  }

  if (battle) {
    return (
      <BattlePanel
        battle={battle}
        title="正式服战斗模拟"
        legalActions={battle.legal_actions}
        enhancedLegalActions={battle.enhanced_legal_actions}
        busy={busy}
        actionError={actionError}
        canUndo={battle.can_undo}
        onCommand={(command) => void submitCommand(command)}
        onUndo={() => void undoCommand()}
        onReset={() => {
          setBattle(undefined);
          setActionError('');
        }}
      />
    );
  }

  return (
    <section className="panel" aria-labelledby="match-title">
      <h3 id="match-title">选择对阵双方</h3>
      <div className="simulation-match">
        <div className="field-zone">
          <label>
            己方编队
            <select
              value={ally?.id ?? ''}
              disabled={!catalog?.teams.length}
              onChange={(event) => setAllyId(event.target.value)}
            >
              <option value="">选择己方编队</option>
              {catalog?.teams.map((team) => (
                <option key={team.id} value={team.id}>
                  {team.name}
                </option>
              ))}
            </select>
          </label>
          {allies && allies.length > 0 && (
            <ul className="simulation-members" aria-label="己方成员">
              {allies.map(({ position, name, character }) => (
                <li key={position} className="simulation-member-chip">
                  <CharacterPortrait character={character} />
                  <span className="simulation-member-name">{name}</span>
                </li>
              ))}
            </ul>
          )}
          {ally && !allies?.length && (
            <p className="muted">这套编队没有上阵角色。</p>
          )}
          {!catalog?.teams.length &&
            (catalogLoading ? (
              <p role="status">正在读取己方编队…</p>
            ) : (
              <button
                className="secondary"
                type="button"
                onClick={() => onEdit('ally')}
              >
                前往己方编队
              </button>
            ))}
        </div>
        <div className="field-zone">
          <div className="simulation-field">
            <span className="field-label">敌方编队</span>
            <button
              type="button"
              className="enemy-select-trigger"
              data-endgame-mode={activeEnemy?.mode}
              onClick={() => setEnemyDialogOpen(true)}
            >
              <span>{activeEnemy ? activeEnemy.title : '选择敌方编队'}</span>
              <span className="enemy-select-badge">
                {activeEnemy ? activeEnemy.modeLabel : '打开选择'}
              </span>
            </button>
          </div>
          {activeEnemy && (
            <>
              <p className="muted">{activeEnemy.subtitle}</p>
              {activeEnemy.stageBuff && (
                <p className="endgame-selected-buff">
                  <strong>场地增益 · {activeEnemy.stageBuff.name}：</strong>
                  {activeEnemy.stageBuff.desc}
                </p>
              )}
              <div className="simulation-enemy-strip" aria-label="敌方成员">
                {activeEnemy.members.map(
                  ({
                    key,
                    wave,
                    name,
                    level,
                    avatar,
                    singleBarHp,
                    phaseCount,
                  }) => (
                    <EnemyUnitChip
                      key={key}
                      avatar={avatar}
                      name={name}
                      level={level}
                      hp={singleBarHp}
                      phaseCount={phaseCount}
                      waveLabel={
                        activeEnemy.members.some((m) => m.wave > 1)
                          ? `W${wave}`
                          : undefined
                      }
                    />
                  ),
                )}
              </div>
            </>
          )}
          {formationIssue && !activeEnemy && (
            <p role="alert">{formationIssue}</p>
          )}
        </div>
      </div>

      {enemyDialogOpen && (
        <EnemySelectionDialog
          selectedKey={activeEnemy?.key}
          initialTab={activeEnemy?.mode ?? 'moc'}
          formations={formations}
          formationIssue={formationIssue}
          onSelect={(encounter) => setSelectedEnemy(encounter)}
          onEditCustom={() => onEdit('enemy')}
          onClose={() => setEnemyDialogOpen(false)}
        />
      )}

      <div className="simulation-launch-slot">
        <MatchLaunch
          selected={Boolean(ally && activeEnemy)}
          checking={checking}
          checkIssue={checkIssue}
          readiness={readiness}
          busy={busy}
          planning={planning}
          actionError={actionError}
          onPlan={() => void startPlan()}
          onBattle={() => void startBattle()}
        />
      </div>
    </section>
  );
}
