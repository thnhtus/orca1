import type { PluginsApi } from '../../../preload/api/plugins/plugin-host-api'
import { hostSubscribe } from './host-events'

export const pluginEvents = {
  subscribePanelPush: (sessionToken, listener) =>
    hostSubscribe(`host:plugins:panel-push:${sessionToken}`, listener),
  onChanged: (callback) => hostSubscribe('host:plugins:changed', callback),
  onViewRequest: (callback) => hostSubscribe('host:plugins:view-request', callback),
  onInstallCountsChanged: (callback) =>
    hostSubscribe('host:plugins:install-counts-changed', callback),
  onAutoUpdateChanged: (callback) => hostSubscribe('host:plugins:auto-update-changed', callback),
  onStatusBarChanged: (callback) => hostSubscribe('host:plugins:status-bar-changed', callback)
} satisfies Pick<
  Required<PluginsApi>,
  | 'subscribePanelPush'
  | 'onChanged'
  | 'onViewRequest'
  | 'onInstallCountsChanged'
  | 'onAutoUpdateChanged'
  | 'onStatusBarChanged'
>
