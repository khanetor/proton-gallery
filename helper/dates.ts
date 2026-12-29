/** Cameras store local time without a zone, so a correct date can still differ from the timeline by a day. */
const TOLERANCE_MS = 2 * 24 * 60 * 60 * 1000;

export type Verdict = 'ok' | 'wrong' | 'unknown';

/** Compares the timeline date with the date the camera recorded, if there is a readable one. */
export function compareDates(timeline: Date, camera: string | undefined): Verdict {
    const cameraMs = camera ? Date.parse(camera) : NaN;
    if (Number.isNaN(cameraMs)) {
        return 'unknown';
    }
    return Math.abs(timeline.getTime() - cameraMs) <= TOLERANCE_MS ? 'ok' : 'wrong';
}

/** Reads the day from names like IMG-20180620-WA0001.jpg. Noon UTC keeps it on that day in most time zones. */
export function dateFromName(name: string): Date | undefined {
    const match = name.match(/(?<!\d)((?:19|20)\d\d)([-_.]?)(\d\d)\2(\d\d)(?!\d)/);
    if (!match) {
        return undefined;
    }
    const day = `${match[1]}-${match[3]}-${match[4]}`;
    const date = new Date(`${day}T12:00:00Z`);
    // Date rolls 31 February over to March, so check that the day survived.
    return !Number.isNaN(date.getTime()) && date.toISOString().startsWith(day) ? date : undefined;
}

const pad = (value: number) => String(value).padStart(2, '0');

/** Day and time as the user sees them, in this computer's time zone. */
export function localDay(ms: number): string {
    const date = new Date(ms);
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function localTime(ms: number): string {
    const date = new Date(ms);
    return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export type DateChange = { uid: string; from: number; to: number };

/**
 * Works out new dates from what the user typed: `2007-06-01` or `2007-06-01 14:30`.
 *
 * `day` puts every photo on that day and keeps its own time, so their order survives.
 * `shift` moves the earliest photo there and keeps the gaps, for a camera whose clock was wrong.
 */
export function planDates(photos: { uid: string; ms: number }[], typed: string, mode: 'day' | 'shift'): DateChange[] {
    const match = typed.trim().match(/^(\d{4})-(\d\d)-(\d\d)(?: (\d\d):(\d\d))?$/);
    const [year, month, day, hour, minute] = (match ?? []).slice(1).map(Number);
    const typedDay = match ? new Date(year!, month! - 1, day!) : undefined;
    if (!match || localDay(typedDay!.getTime()) !== typed.trim().slice(0, 10) || !(Number(match[4] ?? 0) < 24 && Number(match[5] ?? 0) < 60)) {
        throw new Error('Type a date like 2007-06-01 or 2007-06-01 14:30');
    }
    const hasTime = match[4] !== undefined;
    if (hasTime && mode === 'day') {
        throw new Error('"Set day" keeps each photo\'s own time. Leave the time out, or use "Shift together"');
    }
    const onTypedDay = (ms: number) => {
        const own = new Date(ms);
        return new Date(year!, month! - 1, day!, own.getHours(), own.getMinutes(), own.getSeconds()).getTime();
    };

    const earliest = Math.min(...photos.map((photo) => photo.ms));
    const target = hasTime ? new Date(year!, month! - 1, day!, hour, minute).getTime() : onTypedDay(earliest);
    const changes = photos.map(({ uid, ms }) => ({
        uid,
        from: ms,
        to: mode === 'day' ? onTypedDay(ms) : ms + target - earliest,
    }));
    if (changes.some((change) => change.to > Date.now())) {
        throw new Error('That would put photos in the future');
    }
    return changes.filter((change) => change.to !== change.from);
}
