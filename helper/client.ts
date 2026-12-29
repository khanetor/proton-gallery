import { mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

import { CryptoProxy } from '@protontech/crypto';
import { Api as CryptoApi } from '@protontech/crypto/proxy/endpoint/api.ts';
import { MemoryCache, OpenPGPCryptoWithCryptoProxy } from '@protontech/drive-sdk';
import { splitNodeUid } from '@protontech/drive-sdk/internal/uids';
import { ProtonDrivePhotosClient } from '@protontech/drive-sdk/protonDrivePhotosClient';
import { ConsoleLogHandler, LogFilter, LogLevel, Telemetry } from '@protontech/drive-sdk/telemetry';

import { HTTPError } from 'ky';

import { initApi } from '../vendor/sdk/cli/src/api';
import { getConfig } from '../vendor/sdk/cli/src/config';
import { Credentials } from '../vendor/sdk/cli/src/credentials/credentials';
import type { CredentialsStore } from '../vendor/sdk/cli/src/credentials/interface';
import { parseStoredSnapshot } from '../vendor/sdk/cli/src/credentials/parseCredentials';
import sdkChangelog from '../vendor/sdk/client/js/CHANGELOG.md' with { type: 'text' };
import { version } from '../package.json';

// Proton asks third-party apps to identify themselves. Another app is already called Proton Gallery, so this stays distinct.
const APP_VERSION = `external-drive-kha_gallery@${version}-alpha`;
const SDK_VERSION = `js@${String(sdkChangelog).match(/^## js\/v(\S+)/m)![1]}`;

// Our own keychain entry: Proton's CLI has a fixed one, and sharing it would mix up the two sessions.
const SECRET = { service: 'com.khanetor.proton-gallery', name: 'session' };
const store: CredentialsStore = {
    load: async () => parseStoredSnapshot(await Bun.secrets.get(SECRET)),
    save: async (session) => Bun.secrets.set({ ...SECRET, value: JSON.stringify(session) }),
    remove: async () => void (await Bun.secrets.delete(SECRET)),
};

/** Decrypted thumbnails end up here, so only this user may open it. */
export const DATA_DIR = join(
    process.platform === 'darwin'
        ? join(homedir(), 'Library', 'Application Support')
        : process.platform === 'win32'
          ? process.env.LOCALAPPDATA!
          : (process.env.XDG_DATA_HOME ?? join(homedir(), '.local', 'share')),
    'com.khanetor.proton-gallery',
);
mkdirSync(DATA_DIR, { recursive: true, mode: 0o700 });

export type Client = Awaited<ReturnType<typeof connect>>;

export async function connect() {
    const telemetry = new Telemetry({
        logFilter: new LogFilter({ globalLevel: LogLevel.ERROR }),
        logHandlers: [new ConsoleLogHandler()],
        metricHandlers: [],
    });
    const logger = telemetry.getLogger('helper');

    CryptoApi.init({});
    CryptoProxy.setEndpoint(new CryptoApi(), (endpoint) => endpoint.clearKeyStore());

    const config = getConfig({ appVersion: APP_VERSION, sdkVersion: SDK_VERSION, clientUidPrefix: 'proton-gallery' });
    const { auth, addresses, srp, httpClient, apiClient } = await initApi(
        config,
        new Credentials(store, logger),
        logger,
        CryptoProxy,
    );

    const photos = new ProtonDrivePhotosClient({
        config: { baseUrl: config.baseUrl },
        httpClient,
        // shortcut: keys are fetched again on each start, use the CLI's SQLite cache if opening photos feels slow.
        entitiesCache: new MemoryCache(),
        cryptoCache: new MemoryCache(),
        telemetry,
        openPGPCryptoModule: new OpenPGPCryptoWithCryptoProxy(CryptoProxy),
        account: addresses,
        srpModule: srp,
    });

    /** Moves a photo in the timeline. The SDK has no method for this; the file and its encrypted date stay as they are. */
    async function setTimelineDate(uid: string, date: Date): Promise<void> {
        const { volumeId, nodeId } = splitNodeUid(uid);
        try {
            await apiClient.authenticatedRequest.put(
                `${apiClient.baseUrlWithProtocol}/drive/photos/volumes/${volumeId}/links/${nodeId}/capture-time`,
                { json: { CaptureTime: Math.floor(date.getTime() / 1000) } },
            );
        } catch (error) {
            const reason = error instanceof HTTPError ? (error as HTTPError<{ Error?: string }>).data : undefined;
            throw new Error(`Proton refused the new date: ${(typeof reason === 'object' && reason.Error) || error}`);
        }
    }

    return { auth, photos, setTimelineDate };
}
