import type { EncounterReadiness } from './officialClient';

export function MatchLaunch({
  selected,
  checking,
  checkIssue,
  readiness,
  busy,
  planning,
  actionError,
  onPlan,
  onBattle,
}: {
  selected: boolean;
  checking: boolean;
  checkIssue: string;
  readiness?: EncounterReadiness;
  busy: boolean;
  planning: boolean;
  actionError: string;
  onPlan: () => void;
  onBattle: () => void;
}) {
  if (!selected) {
    return (
      <p className="muted">
        请选择一套己方编队和一套敌方编队以校验并开始智能排轴。
      </p>
    );
  }
  if (checking) return <p role="status">正在校验双方战斗规则支持状态…</p>;
  if (checkIssue) return <p role="alert">{checkIssue}</p>;
  if (readiness && !readiness.ready) {
    return (
      <div role="status">
        {readiness.empty_ally_team && (
          <p className="muted">所选己方编队没有上阵角色。</p>
        )}
        {readiness.empty_enemy_formation && (
          <p className="muted">所选敌方编队没有上阵敌人。</p>
        )}
        {readiness.unsupported_allies.length > 0 && (
          <p role="alert">
            暂未接入战斗规则的己方角色：
            {readiness.unsupported_allies.join('、')}。
          </p>
        )}
        {readiness.unsupported_enemies.length > 0 && (
          <p role="alert">
            暂未接入行动逻辑的敌方单位：
            {readiness.unsupported_enemies.join('、')}。
          </p>
        )}
      </div>
    );
  }
  if (!readiness?.ready) return null;

  return (
    <div className="simulation-launch">
      <button
        type="button"
        className="btn-primary"
        disabled={busy || planning}
        onClick={onPlan}
      >
        {planning ? '正在智能排轴…' : '智能排轴'}
      </button>
      <button
        type="button"
        className="secondary"
        disabled={busy || planning}
        onClick={onBattle}
      >
        {busy ? '正在开战…' : '手动模拟'}
      </button>
      {actionError && <p role="alert">{actionError}</p>}
    </div>
  );
}
