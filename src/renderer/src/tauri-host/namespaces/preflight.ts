import type { PreloadApi } from '../../../../preload/api-types'
import {
  getTuiAgentDetectionProbeCommands,
  KNOWN_TUI_AGENT_DETECTION_COMMANDS,
  resolveDetectedTuiAgentIds,
  type TuiAgentDetectionCommand
} from '../../../../shared/agent-launch/catalog/tui-agent-detection-commands'
import { normalizeDisabledTuiAgents } from '../../../../shared/agent-launch/catalog/tui-agent-selection'
import { extractExecutableToken } from '../../../../shared/agent-launch/installation/managed-agent-command-token'
import type { TuiAgent } from '../../../../shared/agent-launch/catalog/tui-agent'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import { readInjectedPlatform } from '../injected'
import type { NamespaceRegistration } from '../namespace-registry'

type PreflightApi = PreloadApi['preflight']
type GlobalSettings = Awaited<ReturnType<PreloadApi['settings']['get']>>

function activeDetectionCommands(
  enabledOnly: boolean | undefined,
  disabledTuiAgents: readonly TuiAgent[] | undefined
): TuiAgentDetectionCommand[] {
  if (!enabledOnly) {
    return KNOWN_TUI_AGENT_DETECTION_COMMANDS
  }
  const disabled = new Set(normalizeDisabledTuiAgents(disabledTuiAgents))
  if (disabled.size === 0) {
    return KNOWN_TUI_AGENT_DETECTION_COMMANDS
  }
  return KNOWN_TUI_AGENT_DETECTION_COMMANDS.filter((command) => !disabled.has(command.id))
}

async function detectLocalAgents(
  args?: Parameters<PreflightApi['detectAgents']>[0]
): Promise<string[]> {
  const settings = await hostCall<GlobalSettings>('settings.get')
  const commands = activeDetectionCommands(args?.enabledOnly, settings.disabledTuiAgents)
  const platform = readInjectedPlatform().platform
  const runtime = platform
  const probeSet = new Set(getTuiAgentDetectionProbeCommands(commands, runtime))
  const overrideTokens = new Map<TuiAgent, string>()
  const overrides = settings.agentCmdOverrides
  if (overrides) {
    for (const [id, rawCmd] of Object.entries(overrides)) {
      const token = extractExecutableToken(rawCmd, { platform })
      if (token && !/[\0\r\n]/.test(token)) {
        // oxlint-disable-next-line typescript/consistent-type-assertions -- SAFETY: keys of agentCmdOverrides are TuiAgent ids.
        overrideTokens.set(id as TuiAgent, token)
        probeSet.add(token)
      }
    }
  }

  const foundList = await hostCall<string[]>('preflight.probeCommands', {
    commands: [...probeSet]
  })
  const found = new Set(foundList)
  const detected = new Set<TuiAgent>(resolveDetectedTuiAgentIds(commands, found, runtime))
  for (const [agentId, token] of overrideTokens) {
    if (found.has(token) && commands.some((cmd) => cmd.id === agentId)) {
      detected.add(agentId)
    }
  }
  return [...detected]
}

const registration: NamespaceRegistration = {
  namespace: 'preflight',
  members: {
    check: (_args?: Parameters<PreflightApi['check']>[0]): ReturnType<PreflightApi['check']> =>
      hostCall<Awaited<ReturnType<PreflightApi['check']>>>('preflight.check'),
    detectAgents: (
      args?: Parameters<PreflightApi['detectAgents']>[0]
    ): ReturnType<PreflightApi['detectAgents']> => detectLocalAgents(args),
    refreshAgents: async (
      args?: Parameters<PreflightApi['refreshAgents']>[0]
    ): ReturnType<PreflightApi['refreshAgents']> => {
      const agents = await detectLocalAgents(args)
      return {
        agents,
        addedPathSegments: [],
        shellHydrationOk: true,
        pathSource: 'shell_hydrate',
        pathFailureReason: 'none'
      }
    },
    zcodeInteractiveCapability: (): ReturnType<PreflightApi['zcodeInteractiveCapability']> =>
      hostCall<Awaited<ReturnType<PreflightApi['zcodeInteractiveCapability']>>>(
        'preflight.zcodeInteractiveCapability'
      ),
    detectRemoteAgents: (args: Parameters<PreflightApi['detectRemoteAgents']>[0]) =>
      hostCall<Awaited<ReturnType<PreflightApi['detectRemoteAgents']>>>(
        'preflight.detectRemoteAgents',
        args
      ),
    detectRemoteWindowsTerminalCapabilities: (
      args: Parameters<PreflightApi['detectRemoteWindowsTerminalCapabilities']>[0]
    ) =>
      hostCall<Awaited<ReturnType<PreflightApi['detectRemoteWindowsTerminalCapabilities']>>>(
        'preflight.detectRemoteWindowsTerminalCapabilities',
        args
      ),
    onWslDistroRunning: (callback: (distro: string) => void) =>
      hostSubscribe('preflight:wslDistroRunning', callback)
  },
  smoke: async () => {
    const status = await hostCall<Awaited<ReturnType<PreflightApi['check']>>>('preflight.check')
    return { preflightGitInstalled: status.git.installed }
  }
}

export default registration
