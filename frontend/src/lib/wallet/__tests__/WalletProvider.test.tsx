import React from 'react';
import { act, render, waitFor } from '@testing-library/react';
import {
  WalletProvider,
  useWallet,
  WALLET_NOT_INSTALLED,
  type WalletContextValue,
} from '../WalletProvider';

const SESSION_STORAGE_KEY = 'predictiq.wallet.wasConnected';

type FreighterMock = {
  isConnected: jest.Mock;
  requestAccess: jest.Mock;
  setAllowed: jest.Mock;
  getAddress: jest.Mock;
  getNetworkDetails: jest.Mock;
  signTransaction: jest.Mock;
};

function makeFreighter(overrides: Partial<FreighterMock> = {}): FreighterMock {
  return {
    isConnected: jest.fn().mockResolvedValue({ isConnected: true }),
    requestAccess: jest.fn().mockResolvedValue({ address: 'GADDRESS1' }),
    setAllowed: jest.fn().mockResolvedValue(undefined),
    getAddress: jest.fn().mockResolvedValue({ address: 'GADDRESS1' }),
    getNetworkDetails: jest.fn().mockResolvedValue({ network: 'TESTNET' }),
    signTransaction: jest.fn().mockResolvedValue({ signedTxXdr: 'SIGNED_XDR' }),
    ...overrides,
  };
}

let latest: WalletContextValue | null = null;

function Probe() {
  latest = useWallet();
  return null;
}

function renderProvider() {
  return render(
    <WalletProvider>
      <Probe />
    </WalletProvider>
  );
}

describe('WalletProvider', () => {
  beforeEach(() => {
    latest = null;
    window.sessionStorage.clear();
    delete window.freighterApi;
  });

  afterEach(() => {
    jest.useRealTimers();
    delete window.freighterApi;
  });

  describe('connect()', () => {
    it('stores the address and network on success', async () => {
      window.freighterApi = makeFreighter() as unknown as Window['freighterApi'];
      renderProvider();

      await act(async () => {
        await latest!.connect();
      });

      expect(latest!.address).toBe('GADDRESS1');
      expect(latest!.network).toBe('TESTNET');
      expect(latest!.error).toBeNull();
      expect(latest!.isInstalled).toBe(true);
      expect(window.sessionStorage.getItem(SESSION_STORAGE_KEY)).toBe('1');
    });

    it('surfaces the error returned by requestAccess', async () => {
      window.freighterApi = makeFreighter({
        requestAccess: jest.fn().mockResolvedValue({ error: 'User declined access' }),
      }) as unknown as Window['freighterApi'];
      renderProvider();

      await act(async () => {
        await latest!.connect();
      });

      expect(latest!.error).toBe('User declined access');
      expect(latest!.address).toBeNull();
      expect(latest!.isConnecting).toBe(false);
    });

    it('reports WALLET_NOT_INSTALLED when the extension is absent', async () => {
      renderProvider();

      await act(async () => {
        await latest!.connect();
      });

      expect(latest!.error).toBe(WALLET_NOT_INSTALLED);
      expect(latest!.isInstalled).toBe(false);
      expect(latest!.address).toBeNull();
    });
  });

  describe('polling loop', () => {
    it('updates the context address when the account switches', async () => {
      jest.useFakeTimers();
      const api = makeFreighter();
      window.freighterApi = api as unknown as Window['freighterApi'];
      renderProvider();

      await act(async () => {
        await latest!.connect();
      });
      expect(latest!.address).toBe('GADDRESS1');

      api.getAddress.mockResolvedValue({ address: 'GADDRESS2' });
      api.getNetworkDetails.mockResolvedValue({ network: 'PUBLIC' });

      await act(async () => {
        await jest.advanceTimersByTimeAsync(3000);
      });

      expect(latest!.address).toBe('GADDRESS2');
      expect(latest!.network).toBe('PUBLIC');
    });

    it('clears the polling interval on unmount', async () => {
      jest.useFakeTimers();
      const api = makeFreighter();
      window.freighterApi = api as unknown as Window['freighterApi'];
      const { unmount } = renderProvider();

      await act(async () => {
        await latest!.connect();
      });

      const clearSpy = jest.spyOn(global, 'clearInterval');
      unmount();
      expect(clearSpy).toHaveBeenCalled();

      api.getAddress.mockClear();
      await act(async () => {
        await jest.advanceTimersByTimeAsync(9000);
      });
      expect(api.getAddress).not.toHaveBeenCalled();
      clearSpy.mockRestore();
    });
  });

  describe('signAndSubmit()', () => {
    it('propagates errors from signTransaction', async () => {
      const api = makeFreighter({
        signTransaction: jest.fn().mockRejectedValue(new Error('User rejected signing')),
      });
      window.freighterApi = api as unknown as Window['freighterApi'];
      renderProvider();

      await act(async () => {
        await latest!.connect();
      });

      await expect(latest!.signAndSubmit('UNSIGNED_XDR')).rejects.toThrow('User rejected signing');
    });

    it('throws WALLET_NOT_INSTALLED when the extension is absent', async () => {
      renderProvider();

      await expect(latest!.signAndSubmit('UNSIGNED_XDR')).rejects.toThrow(WALLET_NOT_INSTALLED);
    });

    it('returns the signed XDR on success', async () => {
      const api = makeFreighter();
      window.freighterApi = api as unknown as Window['freighterApi'];
      renderProvider();

      await act(async () => {
        await latest!.connect();
      });

      let result: { signedTxXdr: string } | undefined;
      await act(async () => {
        result = await latest!.signAndSubmit('UNSIGNED_XDR');
      });

      expect(result).toEqual({ signedTxXdr: 'SIGNED_XDR' });
      expect(api.signTransaction).toHaveBeenCalledWith('UNSIGNED_XDR', {
        address: 'GADDRESS1',
        network: 'TESTNET',
      });
    });
  });

  it('restores a prior session from sessionStorage on mount', async () => {
    window.sessionStorage.setItem(SESSION_STORAGE_KEY, '1');
    window.freighterApi = makeFreighter() as unknown as Window['freighterApi'];
    renderProvider();

    await waitFor(() => expect(latest!.address).toBe('GADDRESS1'));
  });
});
