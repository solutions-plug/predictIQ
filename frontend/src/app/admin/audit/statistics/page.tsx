'use client';

import { useCallback, useEffect, useState } from 'react';
import { api } from '@/lib/api/admin-client';

type Stats = Record<string, Record<string, unknown> | undefined>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function parseStats(raw: unknown): Stats | null {
  if (!isRecord(raw)) return null;
  const actors = raw.actions_by_actor ?? raw.by_actor;
  const days = raw.actions_by_day ?? raw.by_day;
  if (actors !== undefined && !isRecord(actors)) return null;
  if (days !== undefined && !isRecord(days)) return null;
  if (actors === undefined && days === undefined) return null;
  return {
    actions_by_actor: actors as Record<string, unknown> | undefined,
    actions_by_day: days as Record<string, unknown> | undefined,
  };
}

function Section({ title, rows }: { title: string; rows: Record<string, unknown> }) {
  return (
    <section>
      <h2>{title}</h2>
      {Object.entries(rows).map(([k, v]) => (
        <p key={k}>
          {k}: {String(v)}
        </p>
      ))}
    </section>
  );
}

export default function AuditStatistics() {
  const [data, setData] = useState<Stats>();
  const [error, setError] = useState('');
  const [invalid, setInvalid] = useState(false);

  const load = useCallback(() => {
    setError('');
    setInvalid(false);
    setData(undefined);
    api
      .getAuditStatistics()
      .then((d) => {
        const parsed = parseStats(d);
        if (!parsed) {
          setInvalid(true);
          return;
        }
        setData(parsed);
      })
      .catch(() => setError('Unable to load audit statistics'));
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  if (error) {
    return (
      <div role="alert">
        <p>{error}</p>
        <button type="button" onClick={load}>
          Retry
        </button>
      </div>
    );
  }
  if (invalid) {
    return (
      <p role="alert">Received an unexpected audit statistics response.</p>
    );
  }
  if (!data) return <p>Loading…</p>;

  const actors = data.actions_by_actor ?? {};
  const days = data.actions_by_day ?? {};
  if (!Object.keys(actors).length && !Object.keys(days).length) {
    return <p role="status">No audit events recorded.</p>;
  }

  return (
    <main>
      <h1>Audit statistics</h1>
      <Section title="Actions by actor" rows={actors} />
      <Section title="Actions by day" rows={days} />
    </main>
  );
}
