import { expect, test } from 'bun:test';

import { compareDates, dateFromName, localDay, localTime, planDates, planDrop } from './dates';

const timeline = new Date('2007-06-01T12:00:00Z');

test('compares the timeline date with the camera date', () => {
    expect(compareDates(timeline, '2007-06-01T12:00:00.000Z')).toBe('ok');
    expect(compareDates(timeline, '2007-06-02T02:00:00.000+14:00')).toBe('ok');
    expect(compareDates(timeline, '2024-06-01T12:00:00.000Z')).toBe('wrong');
    expect(compareDates(timeline, undefined)).toBe('unknown');
    expect(compareDates(timeline, '0000:00:00 00:00:00')).toBe('unknown');
});

test('reads a date from the file name', () => {
    const day = (name: string) => dateFromName(name)?.toISOString().slice(0, 10);
    expect(day('IMG-20180620-WA0001.jpg')).toBe('2018-06-20');
    expect(day('2019-12-01 party.jpg')).toBe('2019-12-01');
    expect(day('IMG_1985.JPG')).toBeUndefined();
    expect(day('received_2018062012345.jpg')).toBeUndefined();
    expect(day('IMG-20180231-WA0001.jpg')).toBeUndefined();
});

test('plans new dates', () => {
    const at = (day: number, hour: number) => new Date(2024, 4, day, hour, 15).getTime();
    const photos = [
        { uid: 'late', ms: at(3, 18) },
        { uid: 'early', ms: at(1, 9) },
    ];
    const plan = (typed: string, mode: 'day' | 'shift') =>
        planDates(photos, typed, mode).map(({ uid, to }) => `${uid} ${localDay(to)} ${localTime(to)}`);

    expect(plan('2007-06-01', 'day')).toEqual(['late 2007-06-01 18:15', 'early 2007-06-01 09:15']);
    expect(plan('2007-06-01', 'shift')).toEqual(['late 2007-06-03 18:15', 'early 2007-06-01 09:15']);
    expect(plan('2007-06-01 14:00', 'shift')).toEqual(['late 2007-06-03 23:00', 'early 2007-06-01 14:00']);
    expect(plan('2024-05-01', 'shift')).toEqual([]);
    for (const bad of ['', '2007-6-1', '2007-02-30', '2007-06-01 25:00', '9999-01-01']) {
        expect(() => plan(bad, 'shift')).toThrow();
    }
    expect(() => plan('2007-06-01 14:00', 'day')).toThrow();
});

test('plans dates for dropped photos', () => {
    const at = (text: string) => Date.parse(`${text}Z`);
    const library = [
        { uid: 'c', ms: at('2024-05-03T18:00:00') },
        { uid: 'b', ms: at('2024-05-01T09:00:00') },
        { uid: 'x', ms: at('2012-06-10T12:00:00') },
        { uid: 'y', ms: at('2012-06-10T11:59:50') },
        { uid: 'z', ms: at('2005-01-01T00:00:00') },
    ];
    const plan = (uids: string[], grabbed: string, next: string, side: 'newer' | 'older') =>
        planDrop(library, new Set(uids), grabbed, next, side).map(
            ({ uid, to }) => `${uid} ${new Date(to).toISOString().slice(0, 19)}`,
        );

    // Next to a photo: up to a minute away, and never past the photo on the other side.
    expect(plan(['b'], 'b', 'x', 'newer')).toEqual(['b 2012-06-10T12:01:00']);
    expect(plan(['b'], 'b', 'x', 'older')).toEqual(['b 2012-06-10T11:59:55']);
    expect(plan(['b'], 'b', 'z', 'older')).toEqual(['b 2004-12-31T23:59:00']);
    // The grabbed photo lands there and the others keep their distance.
    expect(plan(['b', 'c'], 'b', 'x', 'newer')).toEqual(['c 2012-06-12T21:01:00', 'b 2012-06-10T12:01:00']);
    // From very different times: all together, in the same order.
    expect(plan(['c', 'z'], 'z', 'x', 'newer')).toEqual(['c 2012-06-10T12:01:01', 'z 2012-06-10T12:01:00']);

    expect(() => plan(['b'], 'b', 'b', 'newer')).toThrow();
    expect(() => plan(['b'], 'gone', 'x', 'newer')).toThrow();

    const now = Date.now();
    const recent = [{ uid: 'new', ms: now - 1000 }, { uid: 'late', ms: now - 5000 }, { uid: 'old', ms: now - 90_000_000 }];
    expect(planDrop(recent, new Set(['old']), 'old', 'new', 'newer')[0]!.to).toBeLessThanOrEqual(Date.now());
    expect(() => planDrop(recent, new Set(['old', 'late']), 'old', 'new', 'newer')).toThrow('future');
});
