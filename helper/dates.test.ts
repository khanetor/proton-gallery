import { expect, test } from 'bun:test';

import { compareDates, dateFromName, localDay, localTime, planDates } from './dates';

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
