import type { CharacterSummary } from './client';
import type { OfficialPlanResult } from './officialClient';
import { PlannedBattle } from './PlannedBattle';
import { av } from './Timeline';

export function PlanResultView({
  plan,
  profiles,
  enemyAvatars,
  busy,
  onReplan,
  onReset,
}: {
  plan: OfficialPlanResult;
  profiles: CharacterSummary[];
  enemyAvatars: Record<string, string | null>;
  busy: boolean;
  onReplan: () => void;
  onReset: () => void;
}) {
  const { result, replay, names } = plan;
  const victory = result.victory;
  const allWin = result.win_count === result.sample_count;
  const statusLabel = result.exact
    ? '最优击杀方案'
    : allWin
      ? '多局稳健最优方案'
      : '部分局击杀方案';
  const spreadLabel =
    result.min_av_micros !== null && result.max_av_micros !== null
      ? result.min_av_micros === result.max_av_micros
        ? '无波动'
        : `${av(result.min_av_micros)} ~ ${av(result.max_av_micros)} AV`
      : null;

  return (
    <section className="panel" aria-labelledby="plan-result-title">
      <div className="section-heading">
        <h3 id="plan-result-title">智能排轴结果</h3>
        <div className="battle-toolbar">
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={onReplan}
          >
            {busy ? '正在排轴…' : '重新排轴'}
          </button>
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={onReset}
          >
            返回选队
          </button>
        </div>
      </div>

      {victory && replay ? (
        <>
          <div className="battle-summary" role="status">
            <strong>{statusLabel}</strong>
            {result.mean_av_micros !== null && (
              <span className="numeric">
                <span className="muted">平均行动值</span>{' '}
                {av(result.mean_av_micros)} AV
              </span>
            )}
            {spreadLabel && (
              <span className="numeric">
                <span className="muted">波动区间</span> {spreadLabel}
              </span>
            )}
            <span className="numeric">
              <span className="muted">稳定胜率</span> {result.win_count} /{' '}
              {result.sample_count}
            </span>
            <span className="numeric">
              <span className="muted">代表回放</span> {av(victory.av_micros)} AV
              · {victory.commands.length} 步
            </span>
            <span className="numeric">
              <span className="muted">搜索节点</span> {result.evaluated} /{' '}
              {result.budget}
            </span>
          </div>
          <PlannedBattle
            commands={victory.commands}
            replay={replay}
            names={names}
            profiles={profiles}
            enemyAvatars={enemyAvatars}
          />
        </>
      ) : (
        <div role="status">
          <p>
            未能在当前搜索预算（{result.evaluated} / {result.budget}{' '}
            节点）或回合上限内找到击杀方案。
          </p>
          <p className="muted">可调整己方编队或配装后重试。</p>
        </div>
      )}
    </section>
  );
}
