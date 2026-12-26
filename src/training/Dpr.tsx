import { useMemo, useState } from 'react';
import type { DprScenarioSearch } from '../characters/client';
import { PlannedBattle } from './PlannedBattle';
import { actionName, av, damageNames } from './Timeline';
import type {
  CharacterSummary,
  Command,
  DprResult,
  Name,
  PlannedReplay,
} from './client';
import './dpr.css';

const format = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 0 });
const deltaFormat = new Intl.NumberFormat('zh-CN', {
  maximumFractionDigits: 1,
});

export function formatDprDelta(totalDamage: number, baselineDamage: number) {
  const pct =
    baselineDamage > 0
      ? ((totalDamage - baselineDamage) / baselineDamage) * 100
      : 0;
  const rounded = Math.round(pct * 10) / 10;
  const normalized = Object.is(rounded, -0) ? 0 : rounded;
  const sign = normalized > 0 ? '+' : '';
  const className =
    normalized > 0
      ? 'dpr-delta-positive'
      : normalized < 0
        ? 'dpr-delta-negative'
        : 'dpr-delta-neutral';
  return {
    text: `${sign}${deltaFormat.format(normalized)}%`,
    className,
  };
}

const memospriteNames = new Map([
  ['trailblazer.remembrance:mem', '迷迷'],
  ['character.1402:garmentmaker', '衣匠'],
  ['character.1407:netherwing', '死龙'],
  ['character.1413:evey', '长夜'],
  ['character.1415:demiurge', '德谬歌'],
  ['character.1409:little-ica', '小伊卡'],
]);

export function DprResults({
  result,
  unitName,
  baselineTotalDamage,
  heading = 'DPR 结果',
  headingId = 'dpr-result-title',
  search,
  commands,
  replay,
  profiles,
  replayKey,
}: {
  result: DprResult;
  unitName: (id: string) => string;
  baselineTotalDamage?: number;
  heading?: string;
  headingId?: string;
  search?: DprScenarioSearch;
  commands?: Command[];
  replay?: PlannedReplay;
  profiles?: CharacterSummary[];
  replayKey?: string;
}) {
  const characters = [...result.characters].sort((a, b) => b.dpr - a.dpr);
  const maxContribution = Math.max(
    1,
    ...characters.map(
      ({ own_damage, assist_damage }) => own_damage + assist_damage,
    ),
  );
  const headlineDpr = search ? search.mean_dpr : result.dpr;
  const headlineTotal = search ? search.mean_total_damage : result.total_damage;
  const delta =
    baselineTotalDamage !== undefined
      ? formatDprDelta(headlineTotal, baselineTotalDamage)
      : null;
  const spreadText = search
    ? search.min_total_damage === search.max_total_damage
      ? '无波动'
      : `${format.format(search.min_total_damage / result.cycles)} ~ ${format.format(search.max_total_damage / result.cycles)} / 轮`
    : null;

  return (
    <section className="field-zone dpr-results" aria-labelledby={headingId}>
      <div className="dpr-overview">
        <h3 id={headingId}>{heading}</h3>
        <div className="dpr-overview-stats" role="status">
          <p className="dpr-team-rate">
            <strong>{format.format(headlineDpr)}</strong>
            <span className="muted">
              {search ? '全队每轮均值伤害' : '全队每轮伤害'}
            </span>
          </p>
          <p className="muted">
            前 {result.cycles} 轮{search ? '均值总伤害' : '总伤害'}{' '}
            <strong>{format.format(headlineTotal)}</strong>
            {delta && (
              <>
                {' '}
                <span className={`dpr-delta ${delta.className}`}>
                  ({delta.text})
                </span>
              </>
            )}
          </p>
        </div>
        {search && (
          <div className="dpr-search-meta muted numeric">
            <span>{search.sample_count} 局稳健搜索</span>
            {spreadText && <span>波动 {spreadText}</span>}
            <span>
              节点 {format.format(search.evaluated)} /{' '}
              {format.format(search.budget)}
            </span>
            <span>
              代表局 #{search.representative_seed}
              {commands ? ` · ${commands.length} 步` : ''}
            </span>
          </div>
        )}
      </div>

      <div className="dpr-chart-heading">
        <h4>{search ? '角色每轮贡献（代表局）' : '角色每轮贡献'}</h4>
        <div className="dpr-legend muted">
          <span>
            <span className="dpr-own" aria-hidden="true" />
            自身
          </span>
          <span>
            <span className="dpr-assist" aria-hidden="true" />
            助攻
          </span>
        </div>
      </div>
      <ul className="dpr-contributions" aria-label="角色每轮贡献">
        {characters.map(({ unit_id, own_damage, assist_damage, dpr }) => (
          <li key={unit_id}>
            <details>
              <summary>
                <span className="dpr-character">{unitName(unit_id)}</span>
                <span className="dpr-bar" aria-hidden="true">
                  <span
                    className="dpr-own"
                    style={{
                      width: `${(own_damage / maxContribution) * 100}%`,
                    }}
                  />
                  <span
                    className="dpr-assist"
                    style={{
                      width: `${(assist_damage / maxContribution) * 100}%`,
                    }}
                  />
                </span>
                <strong className="dpr-character-rate">
                  {format.format(dpr)}
                  <span className="muted"> / 轮</span>
                </strong>
              </summary>
              <div className="dpr-breakdown">
                <span className="muted">前 {result.cycles} 轮累计</span>
                <dl>
                  <div>
                    <dt>自身伤害</dt>
                    <dd>{format.format(own_damage)}</dd>
                  </div>
                  <div>
                    <dt>助攻伤害</dt>
                    <dd>{format.format(assist_damage)}</dd>
                  </div>
                </dl>
              </div>
            </details>
          </li>
        ))}
      </ul>

      <h4 className="dpr-target-heading">
        {search ? '逐靶机伤害（代表局）' : '逐靶机伤害'}
      </h4>
      {result.targets.map(({ max_toughness, damage, hits }, index) => (
        <details key={index} className="dpr-damage">
          <summary>
            <span>
              靶机 {index + 1}{' '}
              <span className="muted">· 韧性 {max_toughness}</span>
            </span>
            <strong>{format.format(damage)}</strong>
          </summary>
          {hits.length === 0 ? (
            <p className="muted">本次没有受到伤害。</p>
          ) : (
            <ol className="dpr-hits" aria-label={`靶机 ${index + 1} 伤害明细`}>
              {hits.map((hit, sequence) => (
                <li key={sequence}>
                  <span>
                    <span className="muted">{av(hit.av_micros)} AV</span> ·{' '}
                    {memospriteNames.get(hit.source_id) ??
                      unitName(hit.source_id)}{' '}
                    ·{' '}
                    {actionName(
                      hit.action,
                      hit.source_id.split(':')[0],
                      hit.enhanced,
                    )}
                    {hit.kind !== 'direct' && ` · ${damageNames[hit.kind]}`}
                    {hit.critical && ' · 暴击'} ·{' '}
                    <strong>{format.format(hit.amount)}</strong>
                  </span>
                  <span className="muted">
                    归属{' '}
                    {hit.credits
                      .map(
                        ({ unit_id, amount }) =>
                          `${unitName(unit_id)} ${format.format(amount)}`,
                      )
                      .join('、')}
                  </span>
                </li>
              ))}
            </ol>
          )}
        </details>
      ))}

      {commands && replay && profiles && (
        <DprReplaySection
          key={replayKey ?? `${result.targets.length}:${commands.length}`}
          commands={commands}
          replay={replay}
          profiles={profiles}
          targetCount={result.targets.length}
        />
      )}
    </section>
  );
}

function DprReplaySection({
  commands,
  replay,
  profiles,
  targetCount,
}: {
  commands: Command[];
  replay: PlannedReplay;
  profiles: CharacterSummary[];
  targetCount: number;
}) {
  const [open, setOpen] = useState(false);
  const names = useMemo<Name[]>(() => {
    const entries: Name[] = profiles.map((p) => ({
      id: p.id,
      name: p.name,
      character_id: p.id,
    }));
    for (const [id, name] of memospriteNames) {
      entries.push({ id, name });
    }
    for (let i = 0; i < targetCount; i++) {
      entries.push({ id: `dpr:${i + 1}`, name: `靶机 ${i + 1}` });
    }
    return entries;
  }, [profiles, targetCount]);

  return (
    <details
      className="dpr-replay"
      open={open}
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary>
        <span>排轴操作回放</span>
        <span className="muted numeric">共 {commands.length} 步</span>
      </summary>
      {open && (
        <div className="dpr-replay-body">
          <PlannedBattle
            commands={commands}
            replay={replay}
            names={names}
            profiles={profiles}
          />
        </div>
      )}
    </details>
  );
}
