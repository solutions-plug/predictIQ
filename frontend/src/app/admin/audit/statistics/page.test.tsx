import { fireEvent, render, screen } from '@testing-library/react';
import AuditStatistics from './page';

function mockFetch(body: unknown, ok = true) {
  const f = jest.fn().mockResolvedValue({
    ok,
    status: ok ? 200 : 500,
    statusText: '',
    headers: new Headers(),
    text: async () => JSON.stringify(body),
  });
  global.fetch = f as unknown as typeof fetch;
  return f;
}

it('fetches statistics with the admin key', async () => {
  sessionStorage.setItem('predictiq-admin-key', 'k');
  const f = jest.fn().mockResolvedValue({
    ok: true,
    status: 200,
    statusText: '',
    headers: new Headers(),
    text: async () => JSON.stringify({ actions_by_actor: { alice: 3 } }),
  });
  global.fetch = f as unknown as typeof fetch;
  render(<AuditStatistics />);
  expect(await screen.findByText('alice: 3')).toBeInTheDocument();
  expect(f.mock.calls[0][0]).toContain('/api/v1/audit/statistics');
  expect(f.mock.calls[0][1].headers['X-API-Key']).toBe('k');
});

it('renders the empty state when no events are recorded', async () => {
  sessionStorage.setItem('predictiq-admin-key', 'k');
  mockFetch({ actions_by_actor: {}, actions_by_day: {} });
  render(<AuditStatistics />);
  expect(await screen.findByRole('status')).toHaveTextContent(
    'No audit events recorded.'
  );
});

it('renders an explicit message for an unexpected response shape', async () => {
  sessionStorage.setItem('predictiq-admin-key', 'k');
  mockFetch({ unexpected: true });
  render(<AuditStatistics />);
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'unexpected audit statistics response'
  );
  expect(screen.queryByRole('status')).not.toBeInTheDocument();
});

it('shows an error state with a retry that re-issues the request', async () => {
  sessionStorage.setItem('predictiq-admin-key', 'k');
  const f = mockFetch({ message: 'boom' }, false);
  render(<AuditStatistics />);
  expect(await screen.findByRole('alert')).toHaveTextContent(
    'Unable to load audit statistics'
  );
  const callsBefore = f.mock.calls.length;
  f.mockResolvedValue({
    ok: true,
    status: 200,
    statusText: '',
    headers: new Headers(),
    text: async () => JSON.stringify({ actions_by_actor: { alice: 3 } }),
  });
  fireEvent.click(screen.getByRole('button', { name: /retry/i }));
  expect(await screen.findByText('alice: 3')).toBeInTheDocument();
  expect(f.mock.calls.length).toBeGreaterThan(callsBefore);
});
