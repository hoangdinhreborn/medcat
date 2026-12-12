const { build, Arch, Platform } = require('electron-builder');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const targets = {
  fill: { appId: 'vn.medinet.desktop.fill', artifactName: 'Medinet-Dien-Nhanh-Windows-x64.exe' },
};

async function main() {
  if (process.platform !== 'win32' || process.arch !== 'x64') throw new Error('Cần môi trường đóng gói Windows x64.');
  process.env.CSC_IDENTITY_AUTO_DISCOVERY = 'false';
  const electronVersion = require('electron/package.json').version;
  const electronDist = path.dirname(require('electron'));
  const chosen = process.argv.slice(2);
  for (const target of (chosen.length ? chosen : Object.keys(targets))) {
    if (!Object.hasOwn(targets, target)) throw new Error(`Bản desktop không hợp lệ: ${target}`);
    const projectDir = path.join(root, 'build', 'desktop', target);
    if (!fs.existsSync(path.join(projectDir, 'package.json'))) throw new Error('Chạy npm run build:desktop trước.');
    const { appId, artifactName } = targets[target];
    await build({
      projectDir,
      targets: Platform.WINDOWS.createTarget(['portable'], Arch.x64),
      config: {
        appId,
        electronVersion,
        electronDist,
        asar: true,
        npmRebuild: false,
        directories: { output: path.join(root, 'dist', target) },
        win: { signAndEditExecutable: false },
        portable: { artifactName },
        electronFuses: {
          runAsNode: false,
          enableCookieEncryption: true,
          enableNodeOptionsEnvironmentVariable: false,
          enableNodeCliInspectArguments: false,
          enableEmbeddedAsarIntegrityValidation: true,
          onlyLoadAppFromAsar: true,
          grantFileProtocolExtraPrivileges: false,
        },
      },
    });
  }
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
