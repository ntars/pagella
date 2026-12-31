// Node binding for the pagella C ABI (MB-06).
// Build the native addon with: bash scripts/node_smoke.sh
const addon = require('./pagella.node');
module.exports = {
  version: () => addon.version(),
  text: (pdf) => addon.text(pdf),
  render: (pdf, page, dpi, outPng) => addon.render(pdf, page, dpi, outPng),
  convert: (input, output, fmt = 'pdf') => addon.convert(input, output, fmt),
};
