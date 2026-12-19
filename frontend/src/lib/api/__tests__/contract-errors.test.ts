import {
  describeWriteError,
  getContractErrorCode,
  getWriteActionErrorMessage,
  type WriteAction,
} from '../contractErrors';
import { ApiError } from '../admin-client';

const WRITE_ACTIONS: WriteAction[] = ['bet', 'create', 'cancel', 'resolve', 'dispute', 'claim'];

describe('getWriteActionErrorMessage', () => {
  it.each(WRITE_ACTIONS)('returns an action-specific message for code 101 (%s)', (action) => {
    const message = getWriteActionErrorMessage(101, action);
    expect(message).toMatch(/not authorized/i);
    expect(message).toContain(action === 'dispute' ? 'dispute' : action);
  });

  it('falls back to the shared generic mapping for non-101 codes', () => {
    expect(getWriteActionErrorMessage(160, 'bet')).toBe(
      'An unexpected contract error occurred (code 160).',
    );
  });
});

describe('getContractErrorCode', () => {
  it('reads details.contract_code from an ApiError', () => {
    const error = new ApiError('nope', 400, 'CONTRACT_ERROR', { contract_code: 101 });
    expect(getContractErrorCode(error)).toBe(101);
  });

  it('returns null for an ApiError without details.contract_code', () => {
    expect(getContractErrorCode(new ApiError('nope', 400, 'CONTRACT_ERROR'))).toBeNull();
    expect(
      getContractErrorCode(new ApiError('nope', 400, 'CONTRACT_ERROR', { other: 1 })),
    ).toBeNull();
  });

  it('returns null for a plain Error', () => {
    expect(getContractErrorCode(new Error('boom'))).toBeNull();
  });
});

describe('describeWriteError', () => {
  it('uses the action-specific message for contract error 101', () => {
    const error = new ApiError('nope', 400, 'CONTRACT_ERROR', { contract_code: 101 });
    expect(describeWriteError(error, 'claim')).toBe(
      'You are not authorized to claim winnings for this bet.',
    );
  });

  it('falls back to error.message for non-contract errors', () => {
    expect(describeWriteError(new Error('Network down'), 'bet')).toBe('Network down');
  });

  it('falls back to a generic message for non-Error values', () => {
    expect(describeWriteError('weird', 'bet')).toBe('Something went wrong. Please try again.');
  });
});
