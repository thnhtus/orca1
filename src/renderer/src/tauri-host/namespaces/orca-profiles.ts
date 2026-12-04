import type { PreloadApi } from '../../../../preload/api-types'
import { hostCall } from '../host-call'
import { hostSubscribe } from '../host-events'
import type { NamespaceRegistration } from '../namespace-registry'

type ProfilesApi = PreloadApi['orcaProfiles']

const registration: NamespaceRegistration = {
  namespace: 'orcaProfiles',
  members: {
    list: () => hostCall<Awaited<ReturnType<ProfilesApi['list']>>>('orcaProfiles.list'),
    authStatus: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['authStatus']>>>('orcaProfiles.authStatus'),
    onAuthStatusChanged: (
      callback: Parameters<ProfilesApi['onAuthStatusChanged']>[0]
    ): (() => void) =>
      hostSubscribe<unknown>('orcaProfiles:authStatusChanged', () => {
        callback()
      }),
    createLocal: (args?: Parameters<ProfilesApi['createLocal']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['createLocal']>>>(
        'orcaProfiles.createLocal',
        args ?? {}
      ),
    createCloudLinked: (args?: Parameters<ProfilesApi['createCloudLinked']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['createCloudLinked']>>>(
        'orcaProfiles.createCloudLinked',
        args ?? {}
      ),
    switchProfile: (args: Parameters<ProfilesApi['switchProfile']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['switchProfile']>>>(
        'orcaProfiles.switchProfile',
        args
      ),
    transferProject: (args: Parameters<ProfilesApi['transferProject']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['transferProject']>>>(
        'orcaProfiles.transferProject',
        args
      ),
    findProjectProfiles: (args: Parameters<ProfilesApi['findProjectProfiles']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['findProjectProfiles']>>>(
        'orcaProfiles.findProjectProfiles',
        args
      ),
    connectCurrent: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['connectCurrent']>>>('orcaProfiles.connectCurrent'),
    signInProgress: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['signInProgress']>>>('orcaProfiles.signInProgress'),
    onSignInProgressChanged: (
      callback: Parameters<ProfilesApi['onSignInProgressChanged']>[0]
    ): (() => void) =>
      hostSubscribe<Parameters<Parameters<ProfilesApi['onSignInProgressChanged']>[0]>[0]>(
        'orcaProfiles:signInProgressChanged',
        callback
      ),
    cancelSignIn: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['cancelSignIn']>>>('orcaProfiles.cancelSignIn'),
    refreshAuth: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['refreshAuth']>>>('orcaProfiles.refreshAuth'),
    signOutCurrent: () =>
      hostCall<Awaited<ReturnType<ProfilesApi['signOutCurrent']>>>('orcaProfiles.signOutCurrent'),
    selectOrg: (args: Parameters<ProfilesApi['selectOrg']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['selectOrg']>>>('orcaProfiles.selectOrg', args),
    orgMembersList: (args: Parameters<ProfilesApi['orgMembersList']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['orgMembersList']>>>(
        'orcaProfiles.orgMembersList',
        args
      ),
    orgMemberInvite: (args: Parameters<ProfilesApi['orgMemberInvite']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['orgMemberInvite']>>>(
        'orcaProfiles.orgMemberInvite',
        args
      ),
    orgInviteRevoke: (args: Parameters<ProfilesApi['orgInviteRevoke']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['orgInviteRevoke']>>>(
        'orcaProfiles.orgInviteRevoke',
        args
      ),
    orgMemberChangeRole: (args: Parameters<ProfilesApi['orgMemberChangeRole']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['orgMemberChangeRole']>>>(
        'orcaProfiles.orgMemberChangeRole',
        args
      ),
    orgMemberRemove: (args: Parameters<ProfilesApi['orgMemberRemove']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['orgMemberRemove']>>>(
        'orcaProfiles.orgMemberRemove',
        args
      ),
    openCloudConsole: (args: Parameters<ProfilesApi['openCloudConsole']>[0]) =>
      hostCall<Awaited<ReturnType<ProfilesApi['openCloudConsole']>>>(
        'orcaProfiles.openCloudConsole',
        args
      )
  }
}

export default registration
