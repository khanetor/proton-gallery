import { existsSync, mkdirSync } from 'node:fs';
import { rename, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

import { ThumbnailType } from '@protontech/drive-sdk';

import { type Client, DATA_DIR } from './client';
import { compareDates, localDay, localTime, planDates } from './dates';
import { changeDates, type Photo, readLibrary, refreshLibrary, undoDates } from './library';

/** One JSON object per line on stdin. The app closes stdin when it quits. */
type Request =
    | { cmd: 'login' | 'undo' }
    | { cmd: 'thumbs'; uids: string[] }
    | { cmd: 'preview'; uid: string }
    | { cmd: 'setDates'; uids: string[]; date: string; mode: 'day' | 'shift' };

const THUMBS = join(DATA_DIR, 'thumbs');
const PREVIEWS = join(DATA_DIR, 'previews');
const BATCH = 30;
const MAX_ORIGINAL = 60 * 1024 * 1024;

const send = (event: string, data: object = {}) => process.stdout.write(`${JSON.stringify({ event, ...data })}\n`);
const status = (text: string) => send('status', { text });
const failed = (error: unknown) => send('error', { text: error instanceof Error ? error.message : String(error) });

export async function serve(client: Client) {
    mkdirSync(THUMBS, { recursive: true, mode: 0o700 });
    mkdirSync(PREVIEWS, { recursive: true, mode: 0o700 });
    let library: Photo[] = [];
    // Date changes and refreshes both rewrite the library, so they run one after the other.
    let turn: Promise<unknown> = Promise.resolve();
    const inTurn = (work: () => Promise<void>) => (turn = turn.then(work).catch(failed));

    const refresh = async () => {
        library = await readLibrary();
        if (library.length) {
            sendLibrary(library);
        }
        status('Checking Proton for changes...');
        library = await refreshLibrary(client, (done, total) => status(`Reading new photos: ${done} of ${total}`));
        sendLibrary(library);
        status('');
    };

    if (client.auth.isLoggedIn()) {
        void inTurn(refresh);
    } else {
        send('signedOut');
    }

    const thumbs = thumbnailLoader(client);
    for await (const line of console) {
        if (!line) {
            continue;
        }
        const request = JSON.parse(line) as Request;
        switch (request.cmd) {
            case 'login':
                void inTurn(async () => {
                    await client.auth.authViaWeb((url) => void send('signInUrl', { url }));
                    await refresh();
                });
                break;
            case 'thumbs':
                thumbs(request.uids);
                break;
            case 'preview':
                void loadPreview(client, request.uid, library.find((photo) => photo.uid === request.uid)).catch(failed);
                break;
            case 'setDates':
                void inTurn(async () => {
                    const chosen = new Set(request.uids);
                    const changes = planDates(library.filter((photo) => chosen.has(photo.uid)), request.date, request.mode);
                    const total = changes.length;
                    try {
                        await changeDates(client, library, changes, (done) => status(`Changing dates: ${done} of ${total}`));
                        status(`Changed ${total} ${total === 1 ? 'date' : 'dates'}`);
                    } finally {
                        sendLibrary(library);
                    }
                });
                break;
            case 'undo':
                void inTurn(async () => {
                    try {
                        const count = await undoDates(client, library, (done) => status(`Restoring dates: ${done}`));
                        status(count ? `Restored ${count} dates` : 'Nothing to undo');
                    } finally {
                        sendLibrary(library);
                    }
                });
                break;
        }
    }
}

function sendLibrary(library: Photo[]) {
    const photos = library.map(({ uid, ms, uploaded, name, type, camera }) => ({
        uid,
        name,
        day: localDay(ms),
        time: localTime(ms),
        video: type.startsWith('video/'),
        // Only dated by when it was uploaded, so the date is almost surely wrong.
        undated: !camera && compareDates(new Date(ms), new Date(uploaded).toISOString()) === 'ok',
    }));
    send('library', { photos });
}

/** Loads what is on screen. A new request replaces the one before, so fast scrolling does not build up a queue. */
function thumbnailLoader({ photos }: Client) {
    let wanted: string[] = [];
    let running = 0;
    const busy = new Set<string>();

    const work = async () => {
        running++;
        for (let batch = next(); batch.length; batch = next()) {
            const missing = new Set(batch);
            try {
                for await (const result of photos.iterateThumbnails(batch, ThumbnailType.Type1)) {
                    if (result.ok) {
                        send('thumb', { uid: result.nodeUid, path: await store(THUMBS, result.nodeUid, result.thumbnail) });
                        missing.delete(result.nodeUid);
                    }
                }
            } catch (error) {
                failed(error);
            }
            missing.forEach((uid) => send('thumb', { uid, path: null }));
            batch.forEach((uid) => busy.delete(uid));
        }
        running--;
    };
    const next = () => {
        const batch = wanted.filter((uid) => !busy.has(uid)).slice(0, BATCH);
        batch.forEach((uid) => busy.add(uid));
        wanted = wanted.filter((uid) => !busy.has(uid));
        return batch;
    };

    return (uids: string[]) => {
        const stored = (uid: string) => existsSync(join(THUMBS, uid));
        uids.filter(stored).forEach((uid) => send('thumb', { uid, path: join(THUMBS, uid) }));
        wanted = uids.filter((uid) => !stored(uid));
        for (let started = running; started < 2; started++) {
            void work();
        }
    };
}

/** Proton keeps a screen-sized copy of most photos. Without one, small enough originals are downloaded instead. */
async function loadPreview({ photos }: Client, uid: string, photo?: Photo) {
    let path = join(PREVIEWS, uid);
    if (!existsSync(path)) {
        let found = false;
        for await (const result of photos.iterateThumbnails([uid], ThumbnailType.Type2)) {
            if (result.ok) {
                await store(PREVIEWS, uid, result.thumbnail);
                found = true;
            }
        }
        if (!found && /^image\/(jpeg|png|gif|webp)$/.test(photo?.type ?? '')) {
            found = await downloadOriginal(photos, uid, path);
        }
        if (!found) {
            path = join(THUMBS, uid);
        }
    }
    send('preview', { uid, path: existsSync(path) ? path : null });
}

async function downloadOriginal(photos: Client['photos'], uid: string, path: string): Promise<boolean> {
    const download = new AbortController();
    const downloader = await photos.getFileDownloader(uid, download.signal);
    if ((downloader.getClaimedSizeInBytes() ?? Infinity) > MAX_ORIGINAL) {
        download.abort();
        return false;
    }
    const part = `${path}.part`;
    const writer = Bun.file(part).writer();
    try {
        await downloader.downloadToStream(new WritableStream({ write: (chunk) => void writer.write(chunk) })).completion();
        await writer.end();
        await rename(part, path);
        return true;
    } catch (error) {
        await rm(part, { force: true });
        throw error;
    }
}

async function store(folder: string, uid: string, bytes: Uint8Array): Promise<string> {
    const path = join(folder, uid);
    await writeFile(`${path}.part`, bytes, { mode: 0o600 });
    await rename(`${path}.part`, path);
    return path;
}
