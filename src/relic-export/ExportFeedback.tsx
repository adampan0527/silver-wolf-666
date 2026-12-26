/**
 * Status banners and summary cards for the Account Import view.
 */
import type { ImportedAccount, RelicExport } from './client';

export type ActiveExportStage =
  | 'connecting'
  | 'opening'
  | 'starting'
  | 'waiting'
  | 'saving';

export const exportStageLabels: Record<
  ActiveExportStage,
  { button: string; title: string; detail: string; waiting: boolean }
> = {
  connecting: {
    button: '正在连接…',
    title: '正在连接本机 Archiver…',
    detail: '正在检测 23313 端口是否已有运行中的导出器。',
    waiting: false,
  },
  opening: {
    button: '正在启动 Archiver…',
    title: '正在启动 Archiver…',
    detail: '首次启动会释放内置程序；如系统弹出管理员权限确认，请点击「是」。',
    waiting: false,
  },
  starting: {
    button: '正在加载 Archiver…',
    title: '正在等待 Archiver 就绪…',
    detail: 'Archiver 正在初始化实时导出服务，请稍候，暂勿提前登录游戏。',
    waiting: false,
  },
  waiting: {
    button: '等待游戏登录…',
    title: '已连接 Archiver，等待获取账号信息…',
    detail: '现在可以登录游戏；若已在游戏内，请退回登录界面重新登录。',
    waiting: true,
  },
  saving: {
    button: '正在保存快照…',
    title: '正在保存本地快照…',
    detail: '已收到账号数据，正在校验并写入本地文件。',
    waiting: false,
  },
};

export function ExportProgressBanner({ stage }: { stage: ActiveExportStage }) {
  const info = exportStageLabels[stage];
  const tone = info.waiting
    ? 'export-status--waiting'
    : 'export-status--loading';
  return (
    <div
      className={`export-status ${tone}`}
      role="status"
      aria-live="polite"
      aria-busy={!info.waiting}
    >
      <span className="export-status-icon" aria-hidden="true">
        {info.waiting ? (
          <span className="export-status-dot" />
        ) : (
          <span className="export-spinner" />
        )}
      </span>
      <div className="export-status-body">
        <p className="export-status-title">{info.title}</p>
        <p className="export-status-detail">{info.detail}</p>
      </div>
    </div>
  );
}

export function SnapshotSummary({ result }: { result: RelicExport }) {
  const { account } = result;
  if (!account)
    return <p role="status">已保存 {result.relic_count} 件遗器的快照。</p>;

  const extras = [
    account.trailblazer === 'Stelle' ? '开拓者 星' : null,
    account.trailblazer === 'Caelus' ? '开拓者 穹' : null,
    account.materials === null ? null : `${account.materials} 种背包道具`,
    account.stellar_jade === null ? null : `星琼 ${account.stellar_jade}`,
    account.oneiric_shards === null
      ? null
      : `古老梦华 ${account.oneiric_shards}`,
    account.recon_relics === null
      ? null
      : `奇库寻遗 ${account.recon_relics} 件`,
  ].filter((item) => item !== null);
  return (
    <div role="status">
      <p>
        {account.uid !== null && <>UID {account.uid} · </>}
        已保存 {account.characters} 名角色、{account.light_cones} 张光锥和{' '}
        {result.relic_count} 件遗器。
      </p>
      {extras.length > 0 && <p className="muted">{extras.join(' · ')}</p>}
    </div>
  );
}

export function ImportSummary({
  result: { uid, created, summary: result },
  account,
}: {
  result: ImportedAccount;
  account: boolean;
}) {
  const skipped = result.characters_skipped + result.light_cones_skipped;
  return (
    <div role="status">
      {uid !== null && (
        <p>
          {created ? '已创建账号' : '已更新账号'} UID {uid}。
        </p>
      )}
      {account && (
        <p>
          写入 {result.characters_applied} 名角色的养成数据，保留{' '}
          {result.characters_preserved} 名角色的本地配置。 新增{' '}
          {result.light_cones_added} 张光锥，更新 {result.light_cones_updated}{' '}
          张，装备 {result.light_cones_equipped} 张。
        </p>
      )}
      <p>
        新增 {result.relics.added} 件遗器
        {account && <>，更新 {result.relics_updated} 件</>}，穿戴{' '}
        {result.relics.equipped} 件。
      </p>
      {skipped > 0 && (
        <p className="muted">
          {skipped} 条角色或光锥记录缺少图鉴匹配或完整的养成数据，已跳过。
        </p>
      )}
    </div>
  );
}
