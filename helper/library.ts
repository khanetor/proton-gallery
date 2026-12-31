import { appendFile, readFile, rename, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

import { parseAdditionalNodeMetadata } from '@protontech/drive-sdk/additionalNodeMetadata';

import { type Client, DATA_DIR } from './client';
import type { DateChange } from './dates';

export type Photo = {
    uid: string;
    /** Timeline date. */
    ms: number;
    uploaded: number;
    name: string;
    type: string;
    /** Date recorded by the camera, if Proton has one. */
    camera?: string;
};

const LIBRARY_FILE = join(DATA_DIR, 'library.json');
const CHANGES_FILE = join(DATA_DIR, 'date-changes.jsonl');

/** The photo list from the last run. */
export async function readLibrary(): Promise<Photo[]> {
    return JSON.parse(await readFile(LIBRARY_FILE, 'utf8').catch(() => '[]')) as Photo[];
}

let saved: Promise<unknown> = Promise.resolve();

/** A refresh and a date change can both save at the same time, so writes take turns. */
function saveLibrary(library: Photo[]): Promise<void> {
    const write = async () => {
        await writeFile(`${LIBRARY_FILE}.part`, JSON.stringify(library), { mode: 0o600 });
        await rename(`${LIBRARY_FILE}.part`, LIBRARY_FILE);
    };
    const done = saved.then(write);
    saved = done.catch(() => {});
    return done;
}

/** Photos whose date changed since the refresh began. The timeline it reads may still have their old date. */
const changedNow = new Set<string>();

/**
 * Brings the list up to date in place, so that dates can be changed meanwhile.
 * Only details of new photos are fetched, about 30 a second.
 */
export async function refreshLibrary(
    { photos }: Client,
    library: Photo[],
    onProgress: (done: number, total: number) => void,
): Promise<void> {
    changedNow.clear();
    const known = new Map(library.map((photo) => [photo.uid, photo]));
    const fresh: Photo[] = [];
    const added = new Map<string, number>();
    for await (const { nodeUid: uid, captureTime } of photos.iterateTimeline()) {
        const photo = known.get(uid);
        if (photo) {
            if (!changedNow.has(uid)) {
                photo.ms = captureTime.getTime();
            }
            fresh.push(photo);
        } else {
            added.set(uid, captureTime.getTime());
        }
    }

    let done = 0;
    for await (const node of photos.iterateNodes([...added.keys()])) {
        if (!('uid' in node)) {
            continue;
        }
        fresh.push({
            uid: node.uid,
            ms: added.get(node.uid)!,
            uploaded: node.creationTime.getTime(),
            name: node.name.ok ? node.name.value : '(unreadable name)',
            type: node.mediaType ?? '',
            camera: parseAdditionalNodeMetadata(node.activeRevision?.claimedAdditionalMetadata).Camera?.CaptureTime,
        });
        if (++done % 500 === 0) {
            onProgress(done, added.size);
            await saveLibrary(fresh);
        }
    }
    library.length = 0;
    for (const photo of fresh) {
        library.push(photo);
    }
    library.sort((a, b) => b.ms - a.ms);
    await saveLibrary(library);
}

/** Changes dates on Proton, a few at a time. Old dates are logged first so that `undoDates` can bring them back. */
export async function changeDates(client: Client, library: Photo[], changes: DateChange[], onProgress: (done: number) => void) {
    const batch = Date.now();
    await appendFile(CHANGES_FILE, changes.map((change) => `${JSON.stringify({ batch, ...change })}\n`).join(''), { mode: 0o600 });
    await applyDates(client, library, changes, onProgress);
}

/** Restores the dates from before the last change and forgets that change. Returns how many photos it had. */
export async function undoDates(client: Client, library: Photo[], onProgress: (done: number) => void): Promise<number> {
    const lines = (await readFile(CHANGES_FILE, 'utf8').catch(() => '')).split('\n').filter(Boolean);
    const log = lines.map((line) => JSON.parse(line) as DateChange & { batch: number });
    const last = log.at(-1)?.batch;
    const changes = log.filter((change) => change.batch === last);
    await applyDates(client, library, changes.map(({ uid, from, to }) => ({ uid, from: to, to: from })), onProgress);
    await writeFile(CHANGES_FILE, lines.slice(0, lines.length - changes.length).map((line) => `${line}\n`).join(''));
    return changes.length;
}

async function applyDates(client: Client, library: Photo[], changes: DateChange[], onProgress: (done: number) => void) {
    const byUid = new Map(library.map((photo) => [photo.uid, photo]));
    const queue = [...changes];
    let done = 0;
    const worker = async () => {
        for (let change = queue.shift(); change; change = queue.shift()) {
            await client.setTimelineDate(change.uid, new Date(change.to));
            changedNow.add(change.uid);
            const photo = byUid.get(change.uid);
            if (photo) {
                photo.ms = change.to;
            }
            onProgress(++done);
        }
    };
    const results = await Promise.allSettled([worker(), worker(), worker(), worker()]);
    library.sort((a, b) => b.ms - a.ms);
    await saveLibrary(library);
    const failure = results.find((result) => result.status === 'rejected');
    if (failure) {
        throw new Error(`Changed ${done} of ${changes.length} photos. ${failure.reason?.message ?? failure.reason}`);
    }
}
