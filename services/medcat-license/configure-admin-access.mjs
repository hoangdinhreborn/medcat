// Owner setup helper. No browser cookies, OTPs, or API tokens are collected.
import {spawnSync} from 'node:child_process';
import {createInterface} from 'node:readline/promises';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {ADMIN_ROOT, ORIGIN, accessConfig} from './admin-worker.mjs';

export async function confirmEdge(config, request = fetch) {
  const response = await request(ORIGIN+ADMIN_ROOT, {redirect:'manual', signal:AbortSignal.timeout(8000)});
  if (![302,303,307,308].includes(response.status)) return false;
  const location = response.headers.get('location');
  if (!location) return false;
  const destination = new URL(location,ORIGIN);
  return destination.origin === config.issuer && destination.pathname.startsWith('/cdn-cgi/access/login/');
}

async function configure() {
  const input = createInterface({input:process.stdin, output:process.stdout});
  let raw;
  try {
    const team = (await input.question('Cloudflare Access Team name: ')).trim();
    const aud = (await input.question('Application Audience (AUD) Tag: ')).trim();
    const email = (await input.question('Email quản trị được Allow trong Access: ')).trim();
    raw = JSON.stringify({team,aud,email});
  } finally { input.close(); }
  const config = accessConfig({MEDCAT_ADMIN_ACCESS:raw});
  if (!config) throw new Error('Team name, AUD hoặc email sai định dạng. Chưa thay đổi Worker.');
  if (!await confirmEdge(config)) throw new Error('Hostname chưa chuyển tới đúng Cloudflare Access team. Chưa thay đổi Worker.');
  const wrangler = fileURLToPath(new URL('./node_modules/wrangler/bin/wrangler.js',import.meta.url));
  const cwd = fileURLToPath(new URL('.',import.meta.url));
  const result = spawnSync(process.execPath,[wrangler,'secret','put','MEDCAT_ADMIN_ACCESS','--config','wrangler.production.jsonc'],{
    cwd, input:raw+'\n', stdio:['pipe','inherit','inherit'], windowsHide:true,
  });
  if (result.error || result.status !== 0) throw new Error('Không cập nhật được cấu hình. Kiểm tra Wrangler và quyền Workers.');
  console.log('Đã cập nhật cấu hình. Mở '+ORIGIN+ADMIN_ROOT+' rồi tự kiểm tra đăng nhập OTP, không gửi OTP cho người khác.');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  configure().catch(error => {console.error(error.message); process.exitCode=1;});
}
