import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import AuditLogPage from './page';
import { api } from '@/lib/api/admin-client';

jest.mock('@/lib/api/admin-client', () => ({
  api: { getAuditLogs: jest.fn() },
}));

const getAuditLogs = api.getAuditLogs as jest.Mock;

const log = (id: number, actor: string) => ({
  id,
  actor,
  action: 'update',
  resource_type: 'market',
  timestamp: '2024-01-01T00:00:00.000Z',
  status: 'ok',
});

describe('AuditLogPage', () => {
  beforeEach(() => {
    getAuditLogs.mockReset();
  });

  it('serialises filters and computes the offset from the current page', async () => {
    getAuditLogs.mockResolvedValue({ logs: [log(1, 'alice')] });
    render(<AuditLogPage />);
    await waitFor(() => expect(getAuditLogs).toHaveBeenCalledTimes(1));
    expect(getAuditLogs).toHaveBeenLastCalledWith({
      actor: '',
      action: '',
      from: undefined,
      to: undefined,
      limit: 50,
      offset: 0,
    });

    await userEvent.type(screen.getByLabelText(/actor/i), 'alice');
    await waitFor(() =>
      expect(getAuditLogs).toHaveBeenLastCalledWith(
        expect.objectContaining({ actor: 'alice', limit: 50, offset: 0 })
      )
    );

    await userEvent.type(screen.getByLabelText(/from/i), '2024-01-02T03:04');
    await waitFor(() =>
      expect(getAuditLogs).toHaveBeenLastCalledWith(
        expect.objectContaining({
          actor: 'alice',
          from: new Date('2024-01-02T03:04').toISOString(),
          offset: 0,
        })
      )
    );
  });

  it('renders logs from an array response shape', async () => {
    getAuditLogs.mockResolvedValue([log(1, 'alice')]);
    render(<AuditLogPage />);
    expect(await screen.findByText('alice')).toBeInTheDocument();
  });

  it('renders logs from an object response shape', async () => {
    getAuditLogs.mockResolvedValue({ logs: [log(2, 'bob')] });
    render(<AuditLogPage />);
    expect(await screen.findByText('bob')).toBeInTheDocument();
  });

  it('advances the page offset and resets pagination when a filter changes', async () => {
    getAuditLogs.mockResolvedValue(Array.from({ length: 50 }, (_, i) => log(i, `actor-${i}`)));
    render(<AuditLogPage />);
    await waitFor(() => expect(getAuditLogs).toHaveBeenCalledTimes(1));

    const next = screen.getByRole('button', { name: /next/i });
    await waitFor(() => expect(next).toBeEnabled());
    await userEvent.click(next);
    await waitFor(() =>
      expect(getAuditLogs).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 50 }))
    );
    expect(screen.getByText('Page 2')).toBeInTheDocument();

    await userEvent.type(screen.getByLabelText(/action/i), 'delete');
    await waitFor(() =>
      expect(getAuditLogs).toHaveBeenLastCalledWith(
        expect.objectContaining({ action: 'delete', offset: 0 })
      )
    );
    expect(screen.getByText('Page 1')).toBeInTheDocument();
  });

  it('renders an error alert when the request fails', async () => {
    getAuditLogs.mockRejectedValue(new Error('boom'));
    render(<AuditLogPage />);
    expect(await screen.findByRole('alert')).toHaveTextContent('Unable to load audit logs.');
  });
});
