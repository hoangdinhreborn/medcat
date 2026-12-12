const { spawnSync } = require('node:child_process');
const electron = require('electron');
const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
const child = spawnSync(electron, process.argv.slice(2), { stdio: 'inherit', env });
if (child.error) throw child.error;
process.exitCode = child.status ?? 1;
