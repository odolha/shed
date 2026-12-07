import { clock, whenShort } from './time';

describe('whenShort', () => {
  const now = 1_800_000_000;
  it('says how long ago within the hour, the time alone after', () => {
    expect(whenShort(now - 180, now)).toBe(`${clock(now - 180, now)} · 3 min ago`);
    expect(whenShort(now - 7200, now)).toBe(clock(now - 7200, now));
    expect(whenShort(0, now)).toBe('');
  });
});
