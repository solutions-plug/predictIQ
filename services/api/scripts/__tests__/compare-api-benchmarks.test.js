'use strict';

/**
 * #2087 — Tests for services/api/scripts/compare-api-benchmarks.js.
 *
 * The script is exercised as a child process so that its real exit codes and
 * stdout/stderr are asserted, without changing the script's behaviour.
 */

const { spawnSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const SCRIPT = path.resolve(__dirname, '..', 'compare-api-benchmarks.js');

function makeTmpDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'compare-api-benchmarks-'));
}

function writeJson(dir, name, data) {
  const file = path.join(dir, name);
  fs.writeFileSync(file, JSON.stringify(data), 'utf8');
  return file;
}

function run(args) {
  return spawnSync(process.execPath, [SCRIPT, ...args], { encoding: 'utf8' });
}

describe('compare-api-benchmarks.js', () => {
  let dir;

  beforeEach(() => {
    dir = makeTmpDir();
  });

  afterEach(() => {
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it('exits 0 and skips comparison when the baseline file is missing', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 100 });
    const missingBaseline = path.join(dir, 'does-not-exist.json');

    const result = run([current, missingBaseline]);

    expect(result.status).toBe(0);
    expect(result.stderr).toContain('Baseline file not found');
    expect(result.stdout).not.toContain('Benchmark Comparison');
  });

  it('exits 0 when all benchmarks are within the threshold', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 105 });
    const baseline = writeJson(dir, 'baseline.json', { bench_a: 100 });

    const result = run([current, baseline]);

    expect(result.status).toBe(0);
    expect(result.stdout).toContain('All benchmarks within the 10% regression threshold');
  });

  it('reports a benchmark missing from the current run without failing', () => {
    const current = writeJson(dir, 'current.json', { bench_b: 100 });
    const baseline = writeJson(dir, 'baseline.json', { bench_a: 100, bench_b: 100 });

    const result = run([current, baseline]);

    expect(result.status).toBe(0);
    expect(result.stdout).toContain('missing from current run');
    expect(result.stdout).toContain('bench_a');
  });

  it('reports a new benchmark that has no baseline yet without failing', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 100, bench_new: 50 });
    const baseline = writeJson(dir, 'baseline.json', { bench_a: 100 });

    const result = run([current, baseline]);

    expect(result.status).toBe(0);
    expect(result.stdout).toContain('new benchmark (no baseline yet)');
    expect(result.stdout).toContain('bench_new');
  });

  it('exits 0 when the regression is exactly equal to the threshold', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 110 });
    const baseline = writeJson(dir, 'baseline.json', { bench_a: 100 });

    const result = run([current, baseline, '--threshold', '10']);

    expect(result.status).toBe(0);
    expect(result.stdout).toContain('All benchmarks within the 10% regression threshold');
  });

  it('exits 1 when the regression is greater than the threshold', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 111 });
    const baseline = writeJson(dir, 'baseline.json', { bench_a: 100 });

    const result = run([current, baseline, '--threshold', '10']);

    expect(result.status).toBe(1);
    expect(result.stderr).toContain('regressed by more than 10%');
  });

  it('exits 1 when a benchmark regresses with the default threshold', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 120 });
    const baseline = writeJson(dir, 'baseline.json', { bench_a: 100 });

    const result = run([current, baseline]);

    expect(result.status).toBe(1);
    expect(result.stderr).toContain('regressed by more than 10%');
  });

  it('prints a usage error and exits 1 when required arguments are absent', () => {
    const result = run([]);

    expect(result.status).toBe(1);
    expect(result.stderr).toContain('Usage: node compare-api-benchmarks.js');
  });

  it('prints a usage error and exits 1 when only the current file is given', () => {
    const current = writeJson(dir, 'current.json', { bench_a: 100 });

    const result = run([current]);

    expect(result.status).toBe(1);
    expect(result.stderr).toContain('Usage: node compare-api-benchmarks.js');
  });
});
