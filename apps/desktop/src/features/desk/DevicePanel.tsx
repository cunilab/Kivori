import type { ReactElement, ReactNode } from 'react';
import { Act, Panel, TextAct } from '@/components/solmarin/parts';
import { Known } from '@/components/solmarin/known';
import { uiConnection } from '@/hooks/use-solmarin';
import { useDevMode } from '@/lib/dev-mode';
import type { AppInfoDto, ConnectionStatusDto, FirmwareOfferDto } from '@/lib/ipc/types';
import { format, strings } from '@/lib/i18n/strings';
import { buildNotices } from '../device/build';
import { ProductList } from '../device/ProductList';
import { useReport } from '../device/use-report';
import type { Product } from './use-product';

const t = strings.desk.details;
const d = strings.device;

function Fact({
  label,
  testId,
  children,
}: {
  label: string;
  testId: string;
  children: ReactNode;
}): ReactElement {
  return (
    <div>
      <dt>{label}</dt>
      <dd data-testid={testId}>{children}</dd>
    </div>
  );
}

/** The connected device: what it is, what it runs, and what to do when something is off. */
export function DevicePanel({
  connection,
  appInfo,
  product,
  offer,
  status,
  onUpdates,
  onRestore,
  onClose,
}: {
  connection: ConnectionStatusDto | null;
  appInfo: AppInfoDto | null;
  product: Product;
  offer: FirmwareOfferDto | null;
  /** The words of the status button that opens this. */
  status: string;
  onUpdates: () => void;
  onRestore: () => void;
  onClose: () => void;
}): ReactElement {
  const devMode = useDevMode();
  const report = useReport(connection);
  const device = connection?.device ?? null;
  const ui = uiConnection(connection);
  const { dirty, differs } = buildNotices(device?.build, appInfo?.sourceId, devMode);
  const ready = offer?.kind === 'offerOptional' || offer?.kind === 'required';
  // Nothing was ever connected: help the person find out what they have.
  const first = !device && ui === 'disconnected' && !product.model;

  return (
    <Panel
      title={
        first
          ? strings.deviceMenu.plugTitle
          : (device?.presentation?.displayName ?? device?.identity?.product ?? product.name)
      }
      sub={ui === 'connected' && device?.identity?.known ? t.connected : status}
      onClose={onClose}
    >
      {ready && offer.to ? (
        <div className="offer">
          <div>
            <b>{format(t.update, { version: offer.to })}</b>
            <p className="small">{t.about30}</p>
          </div>
          <Act main onClick={onUpdates}>
            {t.updateNow}
          </Act>
        </div>
      ) : null}
      {dirty ? (
        <div className="offer" data-testid="device-build-dirty">
          <div>
            <b>{d.build.dirtyTitle}</b>
            <p className="small">{d.build.dirtyBody}</p>
          </div>
        </div>
      ) : null}
      {differs && device?.build?.sourceId && appInfo?.sourceId ? (
        <div className="offer" data-testid="device-build-differs">
          <div>
            <b>{d.build.differsTitle}</b>
            <p className="small">
              {format(d.build.differsBody, {
                device: device.build.sourceId,
                app: appInfo.sourceId,
              })}
            </p>
          </div>
        </div>
      ) : null}
      {device ? (
        <dl className="facts field">
          {device.presentation ? (
            <Fact label={t.model} testId="device-model">
              {device.presentation.model}
            </Fact>
          ) : null}
          <Fact label={t.firmware} testId="device-firmware">
            <Known value={device.firmwareVersion} why={strings.why.firmware}>
              {(version) => version}
            </Known>
          </Fact>
          <Fact label={d.board} testId="device-board">
            <Known value={device.identity?.board} why={d.identity.why}>
              {(name) => name}
            </Known>
          </Fact>
          <Fact label={d.hardwareRevision} testId="device-hw-rev">
            <Known value={device.identity?.hwRev} why={d.identity.revisionWhy}>
              {(revision) => revision}
            </Known>
          </Fact>
          {devMode ? (
            <Fact label={d.identitySource} testId="device-identity-source">
              <Known value={device.identity?.source} why={d.identity.why}>
                {(source) => d.identity.sources[source]}
              </Known>
            </Fact>
          ) : null}
          {devMode || device.build?.dirty ? (
            <Fact label={d.build.label} testId="device-build">
              <Known value={device.build} why={d.build.notReported}>
                {(build) =>
                  build.sourceId
                    ? `${build.sourceId}${build.dirty ? `, ${d.build.uncommitted}` : ''}`
                    : d.build.noGit
                }
              </Known>
            </Fact>
          ) : null}
        </dl>
      ) : (
        <p className="field">
          {connection?.incompatibleReason ?? (first ? strings.deviceMenu.plugBody : t.noDevice)}
        </p>
      )}
      {first ? <ProductList products={product.announced ?? []} /> : null}

      <h3>{t.trouble}</h3>
      <p>{product.model && product.layout === 'rotary-three-button' ? t.restart : t.restartUsb}</p>
      <div className="acts field">
        <Act disabled={!connection} onClick={() => void report.copy()}>
          {report.state === 'copied' ? t.copied : t.report}
        </Act>
        <TextAct onClick={onRestore}>{t.restore}</TextAct>
      </div>
      <p className={report.state === 'failed' ? 'small bad' : 'small'} role="status">
        {report.state === 'failed' ? t.copyFailed : t.reportHint}
      </p>
    </Panel>
  );
}
