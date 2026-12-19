import {
  buildPaginationParams,
  CursorPager,
  DEFAULT_LIMIT,
  MAX_LIMIT,
} from '../lib/api/pagination';

describe('buildPaginationParams', () => {
  describe('limit validation', () => {
    it('uses DEFAULT_LIMIT when no limit is provided', () => {
      const params = buildPaginationParams();
      expect(params.limit).toBe(DEFAULT_LIMIT);
    });

    it('uses DEFAULT_LIMIT when limit is undefined', () => {
      const params = buildPaginationParams({ limit: undefined });
      expect(params.limit).toBe(DEFAULT_LIMIT);
    });

    it('accepts an explicit limit within range', () => {
      const params = buildPaginationParams({ limit: 25 });
      expect(params.limit).toBe(25);
    });

    it('accepts a limit equal to MAX_LIMIT', () => {
      const params = buildPaginationParams({ limit: MAX_LIMIT });
      expect(params.limit).toBe(MAX_LIMIT);
    });

    it('throws a RangeError when limit exceeds MAX_LIMIT', () => {
      expect(() => buildPaginationParams({ limit: MAX_LIMIT + 1 })).toThrow(
        RangeError
      );
      expect(() => buildPaginationParams({ limit: MAX_LIMIT + 1 })).toThrow(
        /limit/i
      );
    });

    it('throws a RangeError for non-integer limits', () => {
      expect(() => buildPaginationParams({ limit: 1.5 })).toThrow(RangeError);
      expect(() => buildPaginationParams({ limit: Number.NaN })).toThrow(
        RangeError
      );
      expect(() => buildPaginationParams({ limit: Number.POSITIVE_INFINITY })).toThrow(
        RangeError
      );
    });

    it('throws a RangeError for non-positive limits', () => {
      expect(() => buildPaginationParams({ limit: 0 })).toThrow(RangeError);
      expect(() => buildPaginationParams({ limit: -1 })).toThrow(RangeError);
    });
  });

  describe('offset mode', () => {
    it('omits offset when it is zero', () => {
      const params = buildPaginationParams({ offset: 0 });
      expect(params.offset).toBeUndefined();
      expect('offset' in params).toBe(false);
    });

    it('omits offset when it is not provided', () => {
      const params = buildPaginationParams();
      expect(params.offset).toBeUndefined();
      expect('offset' in params).toBe(false);
    });

    it('includes offset when it is positive', () => {
      const params = buildPaginationParams({ offset: 40 });
      expect(params.offset).toBe(40);
    });

    it('throws a RangeError for negative offsets', () => {
      expect(() => buildPaginationParams({ offset: -1 })).toThrow(RangeError);
      expect(() => buildPaginationParams({ offset: -100 })).toThrow(RangeError);
    });
  });

  describe('cursor mode', () => {
    it('passes the cursor through verbatim', () => {
      const cursor = 'eyJpZCI6MTIzLCJ0cyI6MTcwMDAwMDAwMH0=';
      const params = buildPaginationParams({ cursor });
      expect(params.cursor).toBe(cursor);
    });

    it('passes an arbitrary cursor string through verbatim', () => {
      const cursor = '  opaque/cursor+value==  ';
      const params = buildPaginationParams({ cursor });
      expect(params.cursor).toBe(cursor);
    });

    it('omits cursor when not provided', () => {
      const params = buildPaginationParams();
      expect(params.cursor).toBeUndefined();
      expect('cursor' in params).toBe(false);
    });
  });
});

describe('CursorPager', () => {
  it('starts with no stored cursor', () => {
    const pager = new CursorPager();
    expect(pager.params().cursor).toBeUndefined();
  });

  it('returns params with the default limit before advancing', () => {
    const pager = new CursorPager();
    expect(pager.params().limit).toBe(DEFAULT_LIMIT);
  });

  it('stores the cursor passed to advance and exposes it via params', () => {
    const pager = new CursorPager();
    pager.advance('cursor-1');
    expect(pager.params().cursor).toBe('cursor-1');
  });

  it('replaces the stored cursor on subsequent advance calls', () => {
    const pager = new CursorPager();
    pager.advance('cursor-1');
    pager.advance('cursor-2');
    expect(pager.params().cursor).toBe('cursor-2');
  });

  it('passes the stored cursor through verbatim', () => {
    const pager = new CursorPager();
    const cursor = 'abc/def+ghi==';
    pager.advance(cursor);
    expect(pager.params().cursor).toBe(cursor);
  });

  it('discards the stored cursor when the sort key changes', () => {
    const pager = new CursorPager({ sort: 'createdAt' });
    pager.advance('cursor-1');
    expect(pager.params().cursor).toBe('cursor-1');

    pager.params({ sort: 'updatedAt' });
    expect(pager.params().cursor).toBeUndefined();
  });

  it('keeps the stored cursor when the sort key is unchanged', () => {
    const pager = new CursorPager({ sort: 'createdAt' });
    pager.advance('cursor-1');

    pager.params({ sort: 'createdAt' });
    expect(pager.params().cursor).toBe('cursor-1');
  });

  it('discards the stored cursor when the sort direction changes', () => {
    const pager = new CursorPager({ sort: 'createdAt', order: 'asc' });
    pager.advance('cursor-1');

    pager.params({ sort: 'createdAt', order: 'desc' });
    expect(pager.params().cursor).toBeUndefined();
  });

  it('applies limit validation through params', () => {
    const pager = new CursorPager();
    expect(() => pager.params({ limit: MAX_LIMIT + 1 })).toThrow(RangeError);
  });
});