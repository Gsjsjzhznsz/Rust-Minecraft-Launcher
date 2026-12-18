// Exercise the packaged Q11E script offline, without a device or debugger.
// The script must service JIT26 command 4 (patching) and the legacy 0x69
// JRE mapping callback, and must stay attached after mapping by default.
const vm = require('node:vm'), assert = require('node:assert/strict');
const script = new vm.Script(require('node:fs').readFileSync(process.argv[2], 'utf8'));

function run(mode) {
  let stops = 0, maps = 0, detaches = 0, patches = 0;
  const lines = [];
  const result = script.runInNewContext({
    log: line => lines.push(line), get_pid: () => 1,
    prepare_memory_region: () => { maps++; return mode !== 'mapping-failed'; },
    send_command(op) {
      if (op === 'c') {
        stops++;
        if (mode === 'exit') return 'W00';
        if (mode === 'closed') return '';
        if (stops > (mode === 'patch' || mode === 'patch-detach' ? 1 : 1)) return 'W00';
        if (mode === 'patch' || mode === 'patch-detach') {
          return 'T05thread:1;20:0001000000000000;10:0400000000000000;00:0030000000000000;01:1000000000000000;';
        }
        return 'T05thread:1;20:0001000000000000;10:0000000000000000;00:0010000000000000;01:0000000000000000;';
      }
      if (op === 'D') { detaches++; return 'OK'; }
      if (op.startsWith('m')) return (mode === 'patch' || mode === 'patch-detach') ? 'a0013ed4' : '200d20d4';
      if (op.startsWith('M')) { patches++; return 'OK'; }
      if (op.startsWith('_M')) return mode === 'allocation-failed' ? '' : '1000';
      if (op.startsWith('P0=') && mode === 'rejected') return 'E01';
      return 'OK';
    }
  }, { timeout: 1000 });
  return { result, stops, maps, detaches, patches, lines };
}

const map = run('map');
assert.equal(map.maps, 1, 'mapping');
assert.equal(map.detaches, 0, 'Q11E must stay attached by default');
assert.ok(map.lines.some(x => x.includes('Quartz Q11E map_region')), 'Q11E mapping log');
assert.ok(map.lines.some(x => x.includes('Quartz Q11E prepare_region')), 'Q11E prepare log');

const patch = run('patch');
assert.equal(patch.patches, 1, 'command 4 patch');
assert.equal(patch.maps, 0, 'patching does not map');
assert.equal(patch.detaches, 0, 'patching stays attached');
assert.ok(patch.lines.some(x => x.includes('Quartz Q11E patch_region addr=0x3000')), 'Q11E patch log');
assert.ok(patch.lines.some(x => x.includes('Quartz Q11E patch_region write=OK')), 'Q11E patch write log');

for (const mode of ['exit', 'closed']) {
  const r = run(mode);
  assert.equal(r.detaches, 0, mode + ' detach');
  assert.equal(r.maps, 0, mode + ' map');
}
const failed = run('mapping-failed');
assert.equal(failed.maps, 1, 'failed map attempted');
assert.equal(failed.detaches, 0, 'failed map detach');
assert.ok(failed.lines.some(x => x.includes('mapping incomplete')), 'failed map log');
const allocation = run('allocation-failed');
assert.equal(allocation.detaches, 0, 'allocation detach');
assert.equal(allocation.maps, 0, 'allocation map');
assert.ok(allocation.lines.some(x => x.includes('Failed to allocate RX memory')), 'allocation log');
const rejected = run('rejected');
assert.equal(rejected.detaches, 0, 'rejected detach');
assert.equal(rejected.maps, 1, 'rejected map');
