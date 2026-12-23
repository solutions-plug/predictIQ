import {
  onRateLimited,
  reportRateLimited,
  rateLimitRemainingSeconds,
  isRateLimited,
  _resetRateLimitForTests,
} from '../rateLimit';

describe('rate-limit signal bus (#1339)', () => {
  beforeEach(() => {
    jest.useFakeTimers();
    _resetRateLimitForTests();
  });
  afterEach(() => {
    _resetRateLimitForTests();
    jest.useRealTimers();
  });

  it('opens a cooldown window from Retry-After and reports the remaining seconds', () => {
    const listener = jest.fn();
    onRateLimited(listener);

    reportRateLimited(30);

    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener).toHaveBeenCalledWith(30);
    expect(isRateLimited()).toBe(true);
    expect(rateLimitRemainingSeconds()).toBe(30);
  });

  it('coalesces parallel 429s into a single window (one notification)', () => {
    const listener = jest.fn();
    onRateLimited(listener);

    // three requests hit 429 at the same instant
    reportRateLimited(30);
    reportRateLimited(30);
    reportRateLimited(25);

    expect(listener).toHaveBeenCalledTimes(1);
    expect(rateLimitRemainingSeconds()).toBe(30);
  });

  it('extends the window when a later 429 reaches further out', () => {
    const listener = jest.fn();
    onRateLimited(listener);

    reportRateLimited(10);
    jest.advanceTimersByTime(3000);
    reportRateLimited(20); // ends further out than the remaining ~7s

    expect(listener).toHaveBeenCalledTimes(2);
    expect(rateLimitRemainingSeconds()).toBe(20);
  });

  it('counts down and clears when the window elapses', () => {
    reportRateLimited(5);
    expect(rateLimitRemainingSeconds()).toBe(5);

    jest.advanceTimersByTime(5000);
    expect(rateLimitRemainingSeconds()).toBe(0);
    expect(isRateLimited()).toBe(false);
  });

  it('does not notify again for a shorter 429 later in the window', () => {
    const listener = jest.fn();
    onRateLimited(listener);

    reportRateLimited(30);
    jest.advanceTimersByTime(5000);
    reportRateLimited(10);

    expect(listener).toHaveBeenCalledTimes(1);
    expect(rateLimitRemainingSeconds()).toBe(25);
  });

  it('notifies once per extension, with the new remaining seconds', () => {
    reportRateLimited(10);
    const listener = jest.fn();
    onRateLimited(listener);

    reportRateLimited(20);
    reportRateLimited(20);

    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener).toHaveBeenCalledWith(20);
  });

  it('opens a new window after the previous one elapses', () => {
    const listener = jest.fn();
    onRateLimited(listener);

    reportRateLimited(30);
    jest.advanceTimersByTime(30_000);
    reportRateLimited(5);

    expect(listener).toHaveBeenCalledTimes(2);
    expect(listener).toHaveBeenLastCalledWith(5);
  });

  it.each([NaN, Infinity, 0, -5])('treats an invalid Retry-After (%p) as a 1s window', (value) => {
    const listener = jest.fn();
    onRateLimited(listener);

    reportRateLimited(value);

    expect(listener).toHaveBeenCalledTimes(1);
    expect(listener).toHaveBeenCalledWith(1);
    expect(rateLimitRemainingSeconds()).toBe(1);
    jest.advanceTimersByTime(1000);
    expect(isRateLimited()).toBe(false);
  });

  it('stops notifying a listener after it unsubscribes, leaving others subscribed', () => {
    const removed = jest.fn();
    const kept = jest.fn();
    const unsubscribe = onRateLimited(removed);
    onRateLimited(kept);

    reportRateLimited(5);
    unsubscribe();
    reportRateLimited(10);

    expect(removed).toHaveBeenCalledTimes(1);
    expect(kept).toHaveBeenCalledTimes(2);
  });
});
