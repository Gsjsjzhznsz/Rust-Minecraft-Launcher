// Exercise the packaged script offline, without a device or debugger.
const vm = require('node:vm'), assert = require('node:assert/strict');
const script = new vm.Script(require('node:fs').readFileSync(process.argv[2],'utf8'));
for (const mode of ['ok','exit','closed','failed','rejected','allocation','detach-error']) {
  let stops=0, maps=0, detaches=0;
  const lines=[];
  script.runInNewContext({
    log: line=>lines.push(line), get_pid:()=>1,
    prepare_memory_region:()=>{maps++;return mode!=="failed"},
    send_command(op) {
      if (op==='c') {
        if (++stops>1 || mode==='exit') return 'W00';
        if (mode==='closed') return '';
        return 'T05thread:1;20:0001000000000000;10:0000000000000000;00:0010000000000000;01:0000000000000000;';
      }
      if (op==='D') {detaches++;return mode==='detach-error'?'E01':'OK'}
      if (op.startsWith('m')) return '200d20d4';
      if (op.startsWith('_M')) return mode==='allocation'?'':'1000';
      if (op.startsWith('P0=') && mode==='rejected') return 'E01';
      return 'OK';
    }
  },{timeout:1000});
  const success=mode==='ok'||mode==='detach-error';
  assert.equal(maps,Number(success||mode==='rejected'||mode==='failed'),mode);
  assert.equal(detaches,Number(success),mode);
  assert.equal(lines.includes('Quartz Q10F-r2 detach=OK'),mode==='ok');
  if(success) assert.equal(stops,1);
}
