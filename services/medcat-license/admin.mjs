// Owner-only CLI: runs SQL through an authenticated Wrangler, never through the public Worker.
import {execFileSync} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {fileURLToPath, pathToFileURL} from 'node:url';

const DAY_MS = 86_400_000;
const MAX_DAYS = 3650;
const issue = (prefix, bytes) => prefix + randomBytes(bytes).toString('base64url');
const hash = value => createHash('sha256').update(value).digest('hex');
const quote = value => `'${value.replaceAll("'", "''")}'`;
const safeRef = ref => typeof ref === 'string' && !/[^A-Za-z0-9_…-]/u.test(ref)
  && /^mcl_[A-Za-z0-9_-]{12}(?:…|[A-Za-z0-9_-]{10})?$/u.test(ref);
const usage = 'Usage: node admin.mjs [--remote|--local] [--config PATH] create [--days N] | list | extend REF --days N | revoke REF | unbind REF';

export function parseArgs(argv) {
  const args = [...argv];
  let remote = false;
  let mode = false;
  let config = 'wrangler.jsonc';
  let selectedConfig = false;
  while (args[0] === '--local' || args[0] === '--remote' || args[0] === '--config') {
    const flag = args.shift();
    if (flag === '--config') {
      if (selectedConfig || !args[0] || args[0].startsWith('-')) throw new Error(usage);
      selectedConfig = true;
      config = args.shift();
    } else {
      if (mode) throw new Error(usage);
      mode = true;
      remote = flag === '--remote';
    }
  }
  const command = args.shift();
  if (!['create','list','extend','revoke','unbind'].includes(command)) throw new Error(usage);
  const ref = ['extend','revoke','unbind'].includes(command) ? args.shift() : undefined;
  if (['extend','revoke','unbind'].includes(command) && !safeRef(ref)) throw new Error('Use the full license ID or masked ref from list.');
  let days = 14;
  if (['create','extend'].includes(command) && args[0] === '--days') {
    args.shift();
    const raw = args.shift();
    if (!raw || /[^0-9]/u.test(raw) || raw.length > 4 || !/^[1-9]/u.test(raw)) throw new Error('Days must be an integer from 1 to 3650.');
    days = Number(raw);
    if (days > MAX_DAYS) throw new Error('Days must be an integer from 1 to 3650.');
  } else if (command === 'extend') throw new Error(usage);
  if (args.length) throw new Error(usage);
  return {command, ref, days, remote, config};
}

export function admin({command, ref, days}, run, now = Date.now()) {
  // The CLI calls this after strict argument parsing. SQL literals are additionally quoted;
  // no plaintext invite leaves this process except once through the result written to stdout.
  if (!Number.isSafeInteger(now) || now < 0 || !Number.isSafeInteger(days) || days < 1 || days > MAX_DAYS) throw new Error('Invalid admin input.');
  const invite = () => issue('mci_', 32);
  if (command === 'create') {
    const code = invite();
    const id = issue('mcl_', 16);
    run(`INSERT INTO licenses(id, invite_hash, trial_days, created_at) VALUES(${quote(id)}, ${quote(hash(code))}, ${days}, ${now})`);
    return {licenseId: id, code, days, devices: 1};
  }
  if (command === 'list') {
    return run(`SELECT substr(id,1,16) || '…' AS ref,
      CASE WHEN revoked_at IS NOT NULL THEN 'revoked'
        WHEN expires_at IS NULL THEN 'unactivated' WHEN expires_at<=${now} THEN 'expired'
        WHEN device_hash IS NULL THEN 'unbound' ELSE 'active' END AS status,
      trial_days AS days, created_at AS createdAt, activated_at AS activatedAt, expires_at AS expiresAt,
      device_hash IS NOT NULL AS bound FROM licenses ORDER BY created_at DESC,id LIMIT 1000`)
      .map(row => ({...row, bound: row.bound === 1}));
  }
  if (!safeRef(ref)) throw new Error('Invalid license reference.');
  const prefix = ref.replace(/…$/u, '');
  const target = `id GLOB ${quote(prefix + '*')} AND (SELECT count(*) FROM licenses WHERE id GLOB ${quote(prefix + '*')})=1`;
  const newExpiry = `max(${now}, expires_at)+${days * DAY_MS}`;
  let rows;
  let code;
  switch (command) {
    case 'extend':
      rows = run(`UPDATE licenses SET expires_at=${newExpiry}
        WHERE ${target} AND activated_at IS NOT NULL AND revoked_at IS NULL AND ${newExpiry}<=${now + MAX_DAYS * DAY_MS}
        RETURNING id AS licenseId, expires_at AS expiresAt`);
      break;
    case 'revoke':
      rows = run(`UPDATE licenses SET revoked_at=COALESCE(revoked_at, ${now}), token_hash=NULL, device_hash=NULL
        WHERE ${target} RETURNING id AS licenseId, 'revoked' AS status`);
      break;
    case 'unbind':
      code = invite();
      rows = run(`UPDATE licenses SET invite_hash=${quote(hash(code))}, token_hash=NULL, device_hash=NULL, generation=generation+1
        WHERE ${target} AND revoked_at IS NULL RETURNING id AS licenseId, expires_at AS expiresAt`);
      break;
    default: throw new Error(usage);
  }
  if (rows.length !== 1) throw new Error('No eligible license matched (not found, ambiguous, revoked or duration invalid).');
  return {...rows[0], ...(code ? {code} : {})};
}

function runner({remote, config}) {
  // Invoke an installed Wrangler's JS entry directly so no shell interprets SQL on Windows.
  const wrangler = process.env.MEDCAT_WRANGLER_JS
    || fileURLToPath(new URL('./node_modules/wrangler/bin/wrangler.js', import.meta.url));
  return sql => {
    let raw;
    try {
      raw = execFileSync(process.execPath, [wrangler, 'd1', 'execute', 'DB', remote ? '--remote' : '--local',
        '--config', config, '--json', '--command', sql], {encoding: 'utf8', maxBuffer: 1024 * 1024,
        stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true, timeout: 60_000});
      const result = JSON.parse(raw);
      if (!Array.isArray(result) || result.length !== 1 || result[0].success !== true || !Array.isArray(result[0].results)) throw new Error();
      return result[0].results;
    } catch {
      // Wrangler output can contain provider details. Don't copy logs into the user's issue or chat.
      throw new Error('D1 command failed. Verify Wrangler, config, migration, and Cloudflare access. For an interrupted create/unbind, run list before retrying.');
    }
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    if (process.argv.length === 2 || process.argv[2] === '--help') console.log(usage);
    else {
      const options = parseArgs(process.argv.slice(2));
      console.log(JSON.stringify(admin(options, runner(options))));
    }
  } catch (e) {
    console.error(e instanceof Error ? e.message : 'License administration failed.');
    process.exitCode = 1;
  }
}
