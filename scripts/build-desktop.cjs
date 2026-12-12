// Build only the existing standalone Điền nhanh app. Tổng hợp builds from apps/tong-hop/.
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
if (process.argv[2] && process.argv[2] !== 'fill') throw new Error('Dựng Tổng hợp bằng npm run build:desktop.');
const output = path.join(root, 'build', 'desktop', 'fill');
fs.mkdirSync(output, { recursive: true });
fs.copyFileSync(path.join(root, 'desktop', 'fill', 'main.cjs'), path.join(output, 'main.cjs'));
fs.copyFileSync(path.join(root, 'medinet-dien-nhanh.user.js'), path.join(output, 'medinet-dien-nhanh.user.js'));
fs.writeFileSync(path.join(output, 'package.json'), JSON.stringify({
  name: 'medinet-dien-nhanh', productName: 'Medinet Điền nhanh', version: '1.0.0', description: 'Medinet Điền nhanh', main: 'main.cjs', author: 'hoangdinhreborn',
}, null, 2));
console.log('Đã dựng Điền nhanh.');
