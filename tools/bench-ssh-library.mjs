// Measure the read-only remote metadata protocol over a host-verified SSH link.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { gunzipSync } from 'node:zlib';

const { values } = parseArgs({
  options: {
    host: { type: 'string' },
    path: { type: 'string' },
    'ssh-config': { type: 'string' },
    'page-size': { type: 'string', default: '128' },
    'first-page-size': { type: 'string' },
    compact: { type: 'boolean' },
    runs: { type: 'string', default: '5' },
    'request-delay-ms': { type: 'string', default: '0' },
    'expect-tracks': { type: 'string' },
    help: { type: 'boolean' },
  },
});
if (values.help) {
  console.log('Usage: node tools/bench-ssh-library.mjs --host ALIAS --path /music [--ssh-config FILE] [--page-size 128] [--first-page-size COUNT] [--compact] [--runs 5] [--request-delay-ms 0] [--expect-tracks COUNT]');
  process.exit(0);
}

function integer(value, name, min, max) {
  const number = Number(value);
  if (!Number.isSafeInteger(number) || number < min || number > max) {
    throw new Error(`--${name} must be an integer between ${min} and ${max}`);
  }
  return number;
}

const host = values.host;
const folder = values.path;
if (!host || !/^[a-z0-9_][a-z0-9_.-]*$/i.test(host) || !folder?.startsWith('/')) {
  throw new Error('An SSH config alias or host and an absolute approved folder are required.');
}
const compact = Boolean(values.compact);
const limit = integer(values['page-size'], 'page-size', 1, compact ? 512 : 256);
const firstLimit = integer(values['first-page-size'] ?? Math.min(256, limit), 'first-page-size', 1, 256);
const runs = integer(values.runs, 'runs', 1, 100);
const requestDelay = integer(values['request-delay-ms'], 'request-delay-ms', 0, 2000);
const expected = values['expect-tracks'] === undefined ? null
  : integer(values['expect-tracks'], 'expect-tracks', 1, Number.MAX_SAFE_INTEGER);

function connect() {
  const args = [
    '-T', '-o', 'BatchMode=yes', '-o', 'StrictHostKeyChecking=yes', '-o', 'UpdateHostKeys=no',
    '-o', 'ConnectTimeout=8', '-o', 'ClearAllForwardings=yes', '-o', 'ForwardAgent=no',
    '-o', 'PermitLocalCommand=no', '-o', 'ControlMaster=no', '-o', 'ControlPath=none',
  ];
  if (values['ssh-config']) args.push('-F', values['ssh-config']);
  args.push('--', host, 'tagnetic-remote', 'serve');
  const child = spawn('ssh', args, { stdio: ['pipe', 'pipe', 'inherit'] });
  const lines = createInterface({ input: child.stdout });
  const responses = lines[Symbol.asyncIterator]();
  let failure;
  let sequence = 0;
  child.on('error', error => { failure = error; });
  child.stdin.on('error', error => { failure = error; });

  return {
    async call(method, params) {
      if (failure) throw failure;
      const started = performance.now();
      const id = ++sequence;
      const request = JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n';
      const timeout = setTimeout(() => child.kill(), 30_000);
      let reply;
      try {
        child.stdin.write(request);
        reply = await responses.next();
      } finally {
        clearTimeout(timeout);
      }
      if (failure) throw failure;
      if (reply.done) throw new Error(`SSH ended while waiting for ${method}`);
      // Model sensitivity to request turn count. This delay is not a network shaper.
      if (requestDelay) await delay(requestDelay);
      const envelope = JSON.parse(reply.value);
      if (envelope.jsonrpc !== '2.0' || envelope.id !== id) throw new Error('Mismatched protocol envelope');
      if (envelope.error) throw new Error(`${method}: ${envelope.error.message}`);
      return {
        result: envelope.result,
        elapsed: performance.now() - started,
        bytes: Buffer.byteLength(request) + Buffer.byteLength(reply.value) + 1,
      };
    },
    close() {
      lines.close();
      child.stdin.end();
      child.kill();
    },
  };
}

function percentile(numbers, fraction) {
  const sorted = [...numbers].sort((a, b) => a - b);
  return sorted[Math.ceil(sorted.length * fraction) - 1];
}

async function scan(connection) {
  const started = performance.now();
  const digest = new Map();
  const pageTimes = [];
  let firstRows;
  let cursor;
  let bytes = 0;
  let skipped = 0;
  while (true) {
    const params = cursor ? { path: folder, limit, cursor } : { path: folder, limit: firstLimit };
    const page = await connection.call(cursor && compact ? 'scan.compact' : 'scan', params);
    const result = page.result.encoding === 'gzip'
      ? JSON.parse(gunzipSync(Buffer.from(page.result.data, 'base64'), { maxOutputLength: 1024 * 1024 }))
      : page.result;
    const { files, nextCursor, done, skipped: pageSkipped } = result;
    pageTimes.push(page.elapsed);
    bytes += page.bytes;
    skipped = pageSkipped;
    if (files.length && firstRows === undefined) firstRows = performance.now() - started;
    for (const row of files) {
      if (digest.has(row.path)) throw new Error('The scan returned a duplicate file');
      digest.set(row.path, createHash('sha256').update(JSON.stringify(row)).digest('hex'));
    }
    if (done) break;
    if (!nextCursor) throw new Error('An incomplete scan omitted its continuation');
    cursor = nextCursor;
  }
  const complete = performance.now() - started;
  if (!digest.size || (expected !== null && digest.size !== expected)) {
    throw new Error(`Expected ${expected ?? 'at least one'} track(s), received ${digest.size}`);
  }
  const resultHash = createHash('sha256');
  for (const path of [...digest.keys()].sort()) resultHash.update(digest.get(path));
  return {
    firstRows, complete, p95Page: percentile(pageTimes, 0.95), bytes,
    pages: pageTimes.length, tracks: digest.size, skipped, resultHash: resultHash.digest('hex'),
  };
}

function summary(samples) {
  const metrics = ['firstRows', 'complete', 'p95Page', 'bytes', 'pages', 'tracks', 'skipped'];
  return Object.fromEntries(metrics.map(metric => [
    metric, Math.round(percentile(samples.map(sample => sample[metric]), 0.5) * 100) / 100,
  ]));
}

const newConnection = [];
const reusedConnection = [];
const handshakes = [];
let digest;
let version;
for (let run = 0; run < runs; run += 1) {
  const connection = connect();
  try {
    const hello = await connection.call('hello', { protocol: 1 });
    if (!hello.result?.capabilities.includes('scan')) throw new Error('Server lacks the scan capability');
    const maxScanRows = hello.result.maxScanRows ?? 128;
    if (compact && !hello.result.capabilities.includes('scan.compact')) throw new Error('Server lacks compact continuation');
    if (Math.max(compact ? 0 : limit, firstLimit) > maxScanRows) throw new Error(`Server scan pages are limited to ${maxScanRows} rows`);
    version = hello.result.version;
    handshakes.push(hello.elapsed);
    for (const samples of [newConnection, reusedConnection]) {
      const result = await scan(connection);
      if (digest && result.resultHash !== digest) throw new Error('Scan results changed between runs');
      digest = result.resultHash;
      samples.push(result);
    }
  } finally {
    connection.close();
  }
}

console.log(JSON.stringify({
  protocol: 1, serverVersion: version, runs, pageSize: limit, firstPageSize: firstLimit, compact, requestDelayMs: requestDelay,
  medianHandshakeMs: Math.round(percentile(handshakes, 0.5) * 100) / 100,
  resultHash: digest, newConnection: summary(newConnection), reusedConnection: summary(reusedConnection),
  samples: { newConnection, reusedConnection },
  units: 'Time fields are ms. Bytes count RPC payloads. Filesystem caches are uncontrolled.',
}, null, 2));
