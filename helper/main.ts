import { rm } from 'node:fs/promises';
import { join } from 'node:path';

import {
    generateAdditionalNodeMetadata,
    parseAdditionalNodeMetadata,
} from '@protontech/drive-sdk/additionalNodeMetadata';

import { connect, DATA_DIR } from './client';
import { compareDates, dateFromName } from './dates';
import { type Photo, readLibrary, refreshLibrary } from './library';
import { serve } from './serve';

const USAGE = `Usage: bun run helper <command>

  login                  Sign in on Proton's page in your browser
  logout                 Forget the session and everything saved on this computer
  scan [samples]         Count photos whose timeline date looks wrong. Changes nothing on
                         Proton. Reads EXIF from up to [samples] undated files (default 20)
  serve                  Used by the app: JSON requests on stdin, events on stdout
  set-date <uid> <date>  Change one photo's timeline date, e.g. 2007-06-01T12:00:00Z
  test-date <uid>        Move one photo back a year, check the timeline, then restore it`;

/** Enough of the file to hold its EXIF. Proton still sends the whole 4 MB block. */
const EXIF_BYTES = 512 * 1024;

const [command, ...args] = Bun.argv.slice(2);
const commands: Record<string, () => Promise<void>> = {
    login,
    logout,
    scan,
    serve: () => serve(client),
    'set-date': setDate,
    'test-date': testDate,
};
if (!command || !commands[command]) {
    console.error(USAGE);
    process.exit(2);
}

const client = await connect();
const { auth, photos, setTimelineDate } = client;
if (command !== 'login' && command !== 'serve' && !auth.isLoggedIn()) {
    console.error('Not signed in. Run: bun run helper login');
    process.exit(1);
}
try {
    await commands[command]();
    process.exit(0);
} catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
}

async function login() {
    console.log('This is a third-party application not officially supported by Proton.');
    await auth.authViaWeb((url) => console.log(`Open this link to sign in, then come back here:\n\n${url}\n`));
    console.log('Signed in.');
}

async function logout() {
    await auth.logout();
    await rm(DATA_DIR, { recursive: true, force: true });
    console.log('Signed out and deleted the saved photo list, thumbnails and undo log.');
}

async function scan() {
    const samples = Number(args[0] ?? 20);
    const library = await readLibrary();
    await refreshLibrary(client, library, (done, total) => console.log(`  ${done} of ${total}`));
    const undated = library.filter((photo) => !photo.camera && photo.type.startsWith('image/'));
    for (const photo of undated.slice(0, samples)) {
        photo.camera = await readExifDate(photo.uid, photo.type);
    }

    const isWrong = (photo: Photo, date?: string) => compareDates(new Date(photo.ms), date) === 'wrong';
    const wrong = library.filter((photo) => isWrong(photo, photo.camera));
    const noCamera = library.filter((photo) => !photo.camera);
    const onUploadDay = noCamera.filter((photo) => !isWrong(photo, new Date(photo.uploaded).toISOString()));
    const byName = noCamera.filter((photo) => isWrong(photo, dateFromName(photo.name)?.toISOString()));
    console.log(`
Timeline matches the camera date: ${library.length - wrong.length - noCamera.length}
Timeline differs from it:         ${wrong.length}
No camera date:                   ${noCamera.length}
  dated on the day of upload:     ${onUploadDay.length}
  file name has another date:     ${byName.length}`);
}

async function setDate() {
    const [uid, text] = args;
    const date = new Date(text ?? '');
    if (!uid || Number.isNaN(date.getTime())) {
        throw new Error(USAGE);
    }
    await setTimelineDate(uid, date);
    console.log(`Timeline date is now ${(await readTimeline()).get(uid)?.toISOString()}`);
}

async function testDate() {
    const uid = args[0] ?? '';
    const before = await readTimeline();
    const original = before.get(uid);
    if (!original) {
        throw new Error(`That photo is not in the timeline. Uids are listed in ${join(DATA_DIR, 'library.json')}`);
    }
    const place = (timeline: Map<string, Date>) => `${[...timeline.keys()].indexOf(uid) + 1} of ${timeline.size}`;
    console.log(`Before:   ${original.toISOString()}, place ${place(before)}`);
    console.log(`If this stops halfway, undo with: bun run helper set-date ${uid} ${original.toISOString()}`);

    const target = new Date(original);
    target.setUTCFullYear(target.getUTCFullYear() - 1);
    let moved;
    try {
        await setTimelineDate(uid, target);
        moved = await readTimeline();
        console.log(`Changed:  ${moved.get(uid)?.toISOString()}, place ${place(moved)}`);
    } finally {
        await setTimelineDate(uid, original);
    }
    const after = await readTimeline();
    console.log(`Restored: ${after.get(uid)?.toISOString()}, place ${place(after)}`);

    const works = moved.get(uid)?.getTime() === target.getTime() && after.get(uid)?.getTime() === original.getTime();
    console.log(works ? 'PASS: dates can be fixed in place.' : 'FAIL: the date did not change as asked.');
}

/** Newest first, straight from Proton rather than from a cache. */
async function readTimeline(): Promise<Map<string, Date>> {
    const timeline = new Map<string, Date>();
    for await (const item of photos.iterateTimeline()) {
        timeline.set(item.nodeUid, item.captureTime);
    }
    return timeline;
}

async function readExifDate(uid: string, mediaType: string): Promise<string | undefined> {
    // The SDK allows five open downloads. One that is not read to the end keeps its slot until aborted.
    const download = new AbortController();
    try {
        const stream = (await photos.getFileDownloader(uid, download.signal)).getSeekableStream();
        const { value } = await stream.read(EXIF_BYTES);
        const file = { lastModified: 0, arrayBuffer: async () => new Uint8Array(value).buffer };
        return (await generateAdditionalNodeMetadata(file, mediaType)).additionalMetadata.Camera?.CaptureTime;
    } catch (error) {
        console.error(`Could not read ${uid}: ${error instanceof Error ? error.message : error}`);
        return undefined;
    } finally {
        download.abort();
    }
}
