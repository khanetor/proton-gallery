import { existsSync, mkdirSync } from 'node:fs';
import { rename, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

import { type NodeResult, ThumbnailType } from '@protontech/drive-sdk';

import { type Client, DATA_DIR } from './client';
import { compareDates, localDay, localTime, planDates } from './dates';
import { changeDates, type Photo, readLibrary, refreshLibrary, undoDates } from './library';

/** One JSON object per line on stdin. The app closes stdin when it quits. */
type Request =
    | { cmd: 'login' | 'undo' }
    | { cmd: 'thumbs'; uids: string[] }
    | { cmd: 'preview'; uid: string }
    | { cmd: 'setDates'; uids: string[]; date: string; mode: 'day' | 'shift' }
    | { cmd: 'album'; uid: string }
    | { cmd: 'addToAlbum'; uid: string; uids: string[] }
    | { cmd: 'createAlbum'; name: string; uids: string[] }
    | { cmd: 'removeFromAlbum'; uid: string; uids: string[] };

const THUMBS = join(DATA_DIR, 'thumbs');
const PREVIEWS = join(DATA_DIR, 'previews');
const BATCH = 30;
const MAX_ORIGINAL = 60 * 1024 * 1024;

const send = (event: string, data: object = {}) => process.stdout.write(`${JSON.stringify({ event, ...data })}\n`);
const status = (text: string) => send('status', { text });
const count = (number: number, noun: string) => `${number} ${noun}${number === 1 ? '' : 's'}`;
const failed = (error: unknown) => send('error', { text: error instanceof Error ? error.message : String(error) });

export async function serve(client: Client) {
    mkdirSync(THUMBS, { recursive: true, mode: 0o700 });
    mkdirSync(PREVIEWS, { recursive: true, mode: 0o700 });
    let library: Photo[] = [];
    // Date changes and refreshes both rewrite the library, so they run one after the other.
    const inTurn = queue();
    const albumTurn = queue();

    const refresh = async () => {
        library = await readLibrary();
        if (library.length) {
            sendLibrary(library);
        }
        void albumTurn(() => sendAlbums(client));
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
                        status(`Changed ${count(total, 'date')}`);
                    } finally {
                        sendLibrary(library);
                    }
                });
                break;
            case 'album':
                void sendAlbum(client, request.uid).catch(failed);
                break;
            case 'addToAlbum':
                void albumTurn(() => addToAlbum(client, request.uid, request.uids));
                break;
            case 'createAlbum':
                void albumTurn(async () => {
                    const album = await client.photos.createAlbum(request.name);
                    await addToAlbum(client, album.uid, request.uids);
                });
                break;
            case 'removeFromAlbum':
                void albumTurn(async () => {
                    const removed = client.photos.removePhotosFromAlbum(request.uid, request.uids);
                    await changeAlbum(client, request.uid, 'Removed', removed, request.uids.length);
                });
                break;
            case 'undo':
                void inTurn(async () => {
                    try {
                        const restored = await undoDates(client, library, (done) => status(`Restoring dates: ${done}`));
                        status(restored ? `Restored ${count(restored, 'date')}` : 'Nothing to undo');
                    } finally {
                        sendLibrary(library);
                    }
                });
                break;
        }
    }
}

/** Runs work one after the other. A failure is reported and does not stop what comes next. */
function queue() {
    let last: Promise<unknown> = Promise.resolve();
    return (work: () => Promise<void>) => (last = last.then(work).catch(failed));
}

async function sendAlbums({ photos }: Client) {
    const albums = [];
    for await (const { uid, name, album } of photos.iterateAlbums()) {
        albums.push({ uid, name: name.ok ? name.value : '(unreadable name)', count: album?.photoCount ?? 0 });
    }
    albums.sort((a, b) => a.name.localeCompare(b.name));
    send('albums', { albums });
}

async function albumPhotos({ photos }: Client, album: string): Promise<string[]> {
    const uids = [];
    for await (const { nodeUid } of photos.iterateAlbum(album)) {
        uids.push(nodeUid);
    }
    return uids;
}

async function sendAlbum(client: Client, uid: string) {
    send('album', { uid, photos: await albumPhotos(client, uid) });
}

async function addToAlbum(client: Client, album: string, uids: string[]) {
    const present = new Set(await albumPhotos(client, album));
    const missing = uids.filter((uid) => !present.has(uid));
    await changeAlbum(client, album, 'Added', client.photos.addPhotosToAlbum(album, missing), missing.length);
}

/** Follows a change to an album, then shows the album as Proton has it, also when only part of it worked. */
async function changeAlbum(
    client: Client,
    album: string,
    verb: 'Added' | 'Removed',
    results: AsyncIterable<NodeResult>,
    total: number,
) {
    let done = 0;
    let reason: unknown;
    try {
        for await (const result of results) {
            if (result.ok) {
                status(`${verb} ${++done} of ${count(total, 'photo')}`);
            } else {
                reason = result.error;
            }
        }
    } catch (error) {
        reason = error;
    }
    await sendAlbums(client);
    await sendAlbum(client, album);
    if (reason) {
        throw new Error(`${verb} ${done} of ${count(total, 'photo')}. ${reason instanceof Error ? reason.message : reason}`);
    }
    status(total ? `${verb} ${count(total, 'photo')}` : 'Already in that album');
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
