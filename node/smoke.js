// Smoke test for the Node binding (MB-06).
const fs = require('fs');
const os = require('os');
const path = require('path');
const pagella = require('./index.js');

if (!pagella.version().startsWith('1.')) throw new Error('bad version');
const text = pagella.text('corpus/cn/x06/x06-001.pdf');
if (!text.includes('Filter')) throw new Error('unexpected text: ' + JSON.stringify(text));
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pagella-node-'));
pagella.render('corpus/cn/x06/x06-001.pdf', 1, 72.0, path.join(dir, 'page.png'));
if (fs.statSync(path.join(dir, 'page.png')).size === 0) throw new Error('empty png');
pagella.convert('corpus/realistic/docx/real-01.docx', path.join(dir, 'out.pdf'), 'pdf');
if (!fs.readFileSync(path.join(dir, 'out.pdf')).subarray(0, 5).equals(Buffer.from('%PDF-'))) {
  throw new Error('bad pdf');
}
let threw = false;
try { pagella.text('/nonexistent-pagella.pdf'); } catch (e) { threw = true; }
if (!threw) throw new Error('expected an error');
console.log('node ok version=' + pagella.version() + ' text_len=' + text.length);
