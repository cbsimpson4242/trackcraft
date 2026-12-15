// SPDX-License-Identifier: GPL-3.0-or-later
// Run from the project root, with Node >=22 and Chromium on PATH.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync,rmSync,writeFileSync,readFileSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {pathToFileURL} from 'node:url';
import assert from 'node:assert/strict';
const profile=mkdtempSync(join(tmpdir(),'trackcraft-check-'));
const bin=process.env.CHROMIUM||'chromium';
const browser=spawn(bin,['--headless','--disable-gpu','--no-first-run','--disable-background-networking',
  '--mute-audio','--use-fake-device-for-media-stream','--use-fake-ui-for-media-stream','--autoplay-policy=no-user-gesture-required','--remote-debugging-pipe','--user-data-dir='+profile],
  {stdio:['ignore','ignore','inherit','pipe','pipe']});
let serial=0,part='',tab;
const requests=new Map(),errors=[];
function call(method,params={},sessionId=tab){
  return new Promise((ok,fail)=>{
    const id=++serial;requests.set(id,{ok,fail});
    browser.stdio[3].write(JSON.stringify({id,method,params,sessionId})+'\0');
  });
}
browser.stdio[4].setEncoding('utf8').on('data',chunk=>{
  const frames=(part+chunk).split('\0');part=frames.pop();
  for(const frame of frames){
    const m=JSON.parse(frame),r=requests.get(m.id);
    if(r){
      requests.delete(m.id);
      if(m.error)r.fail(Error(m.error.message));else r.ok(m.result);
    }
    if(m.method==='Runtime.consoleAPICalled'&&m.params.type==='error')errors.push(m.params.args[0].description||m.params.args[0].value);
    if(m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails.exception?.description);
  }
});
async function evaluate(expression){
  const r=await call('Runtime.evaluate',{expression,awaitPromise:true,userGesture:true,returnByValue:true});
  if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text);
  return r.result.value;
}
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const timeout=setTimeout(()=>{browser.kill();console.error('Timed out');process.exitCode=1},70000);
try{
  const {targetId}=await call('Target.createTarget',{url:'about:blank'});
  tab=(await call('Target.attachToTarget',{targetId,flatten:true})).sessionId;
  await call('Runtime.enable');await call('Page.enable');
  await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,mobile:false,deviceScaleFactor:1});
  let page=resolve(process.argv[2]||'index.html');
  if(process.argv[2]==='engine'){
    page=join(profile,'test.html');
    writeFileSync(page,'<body><script>'+readFileSync('engine.js','utf8')+'</script></body>');
  }
  await call('Page.navigate',{url:pathToFileURL(page).href});
  await sleep(800);
  const capture=async name=>{
    if(!process.env.SHOTS)return;
    await sleep(200);
    const {data}=await call('Page.captureScreenshot',{format:'png'});
    writeFileSync(join(process.env.SHOTS,name+'.png'),Buffer.from(data,'base64'));
  };
  assert.equal(await evaluate('window.TC?.state.tracks.length'),8,JSON.stringify(errors));
  if(process.argv[2]!=='engine'){
    await evaluate('window.confirm=()=>true;true');
    if(process.env.SESSION){
      await evaluate('window.confirm=()=>true;true');
      const {root}=await call('DOM.getDocument');
      const {nodeId}=await call('DOM.querySelector',{nodeId:root.nodeId,selector:'#fOpen'});
      await call('DOM.setFileInputFiles',{nodeId,files:[resolve(process.env.SESSION)]});
      for(let n=0;n<100&&await evaluate('TC.state.tracks.length!==10');n++)await sleep(50);
      assert.deepEqual(await evaluate('[TC.state.beats,TC.state.tracks.length,TC.state.markers.length,TC.state.tracks[9]?.instrument?.type]'),[384,10,9,'pad']);
      assert.ok(await evaluate('document.querySelectorAll("#lanes .clip").length>30'));
      assert.ok(await evaluate('document.querySelector("#tl").scrollWidth<=document.querySelector("#tl").clientWidth+2'));
      await capture('song');
      await evaluate('TC.demo();true');
      console.log('PASS re-open full 96-bar project through file picker');
    }
    await capture('arrange');
    for(const width of [1280,1366,1440,1600,1920]){
      await call('Emulation.setDeviceMetricsOverride',{width,height:900,mobile:false,deviceScaleFactor:1});
      await sleep(75);
      const bounds=await evaluate('["#top","#tools"].map(s=>{const n=document.querySelector(s);return n.scrollWidth-n.clientWidth})');
      assert.deepEqual(bounds,[0,0],'toolbar widths at '+width);
      console.log('PASS toolbar widths at '+width);
    }
    await call('Emulation.setDeviceMetricsOverride',{width:1440,height:900,mobile:false,deviceScaleFactor:1});
    await sleep(120);
    const click=selector=>evaluate('document.querySelector('+JSON.stringify(selector)+').click()');
    await click('#btnPlay');await sleep(280);
    assert.ok(await evaluate('TC.state.playing&&TC.position()>0'));
    await click('#btnStop');
    await click('[data-v="mix"]');
    assert.ok(await evaluate('document.querySelector("#mix").offsetWidth>0'));
    await capture('mix');
    await click('[data-v="arr"]');
    await click('#tgL');
    assert.ok(await evaluate('document.querySelector("#ln").offsetWidth>0'));
    await capture('launcher');
    await click('#tgL');
    await click('#tgB');
    assert.equal(await evaluate('document.querySelector("#br").offsetWidth'),0);
    await click('#tgB');
    await click('#btnMore');
    assert.ok(await evaluate('document.querySelector("#menu").textContent.includes("Capture clip launches")'));
    await click('#btnMore');
    await click('#tracks .trk');
    assert.equal(await evaluate('TC.state.selected===TC.state.tracks[0].id'),true);
    await click('#btnNew');
    assert.equal(await evaluate('TC.state.tracks.length'),0);
    await click('#addInst');await click('#menu [data-mi="0"]');
    await click('#dvb [data-pr]');
    await evaluate('(()=>{const g=document.querySelector("#prg"),r=g.getBoundingClientRect();g.dispatchEvent(new MouseEvent("click",{bubbles:true,clientX:r.left+86,clientY:r.top+88}));return true})()');
    assert.equal(await evaluate('TC.state.tracks[0].instrument.notes.length'),1);
    console.log('PASS piano-roll note input');await capture('piano-roll');
    await evaluate('document.querySelector("#dlg").close()');await sleep(90);
    await click('#dvb [data-auto]');
    assert.ok(await evaluate('document.querySelector("#aed").getBoundingClientRect().width>0'));
    await evaluate('document.querySelector("#dlg").close()');await sleep(90);
    await click('#btnExport');
    assert.equal(await evaluate('document.querySelector("#dlgBody input[name=bits]:checked").value'),'24');
    await click('#dlg [data-x=cancel]');await sleep(90);
    await click('#btnDemo');
    assert.equal(await evaluate('TC.state.tracks.length'),8);
    await click('#dvb [data-addmenu]');await click('#menu [data-mi="0"]');
    assert.ok(await evaluate('TC.state.tracks[1].devices.length===3'));
    await click('#dvb [data-pw]');
    assert.ok(await evaluate('!TC.state.tracks[1].devices[0].enabled'));
    await click('#dvb [data-rm]');
    assert.ok(await evaluate('TC.state.tracks[1].devices.length===2'));
    await click('#tracks [data-ms=mute]');
    assert.ok(await evaluate('TC.state.tracks[0].mute'));
    await evaluate('window.confirm=()=>true;TC.demo();true');
    console.log('PASS Arrange, Mix, Launcher, Browser, New, Demo, Play, Stop');
  }
  if(process.env.DEMO){
    await evaluate(`(async()=>{
      HTMLAnchorElement.prototype.click=()=>{};
      URL.createObjectURL=blob=>{window.demoBlob=blob;return "blob:demo"};
      await TC.exportWav();
    })()`);
    const size=await evaluate('demoBlob.size'),data=[];
    for(let i=0;i<size;i+=49152){
      const block=await evaluate('demoBlob.slice('+i+','+(i+49152)+').arrayBuffer().then(b=>btoa(String.fromCharCode(...new Uint8Array(b))))');
      data.push(Buffer.from(block,'base64'));
    }
    writeFileSync(process.env.DEMO,Buffer.concat(data));
  }
  if(process.env.SONG){
    await call('Browser.setDownloadBehavior',{behavior:'allow',downloadPath:resolve(process.env.SONG)});
    const song=await evaluate(readFileSync('tests/song.js','utf8'));
    assert.equal(song[0],384);
    console.log(song);
    await sleep(1600);
    await evaluate('window.TC.demo();true');
  }
  const report=await evaluate('('+exercise.toString()+')()');
  console.log(JSON.stringify(report,null,2));
  console.log(await evaluate(readFileSync('tests/workflows.js','utf8')));
  if(process.env.ARTIFACTS){
    for(const [key,name] of [['roomSession','Room.trackcraft'],['roomWav','Room.wav'],['exampleSession','Test.trackcraft'],['stemsBlob','Test.zip'],['songProject','Night-Ferry.trackcraft'],['songWav','Night-Ferry.wav']]){
      const size=await evaluate(key+'.size'),data=[];
      for(let i=0;i<size;i+=49152){
        const block=await evaluate(key+'.slice('+i+','+(i+49152)+').arrayBuffer().then(b=>btoa(String.fromCharCode(...new Uint8Array(b))))');
        data.push(Buffer.from(block,'base64'));
      }
      writeFileSync(join(process.env.ARTIFACTS,name),Buffer.concat(data));
    }
  }
  assert.deepEqual(errors,[]);
  console.log('PASS');
} finally {
  clearTimeout(timeout);
  if(browser.exitCode===null&&browser.signalCode===null){
    const done=once(browser,'exit'); browser.kill();await done;
  }
  rmSync(profile,{recursive:true,force:true,maxRetries:3});
}
async function exercise(){
  const checks=[];
  function check(v,name){if(!v)throw Error(name+' · '+TC.state.message);checks.push(name)}
  const wait=ms=>new Promise(r=>setTimeout(r,ms));
  window.confirm=()=>true;
  let last;
  URL.createObjectURL=b=>{last=b;return 'blob:mock'};
  HTMLAnchorElement.prototype.click=()=>{};
  async function bounce(){
    last=null;await TC.exportWav();check(last?.type==='audio/wav','export audio');
    const wav=await last.arrayBuffer();
    const d=new DataView(wav);
    check(d.getUint32(24,true)===48000&&d.getUint16(22,true)===2&&d.getUint32(40,true)===wav.byteLength-44,'stereo 48k PCM');
    return new Int16Array(wav,44);
  }
  function rms(a,side=0){
    let sum=0;for(let i=side;i<a.length;i+=2)sum+=a[i]**2;
    return Math.sqrt(sum/(a.length/2));
  }
  await TC.play();await wait(300);
  check(TC.position()>.15&&TC.level()>0,'transport + nonzero meter');
  TC.launch(TC.state.tracks.at(-1).id);await wait(600);
  check(TC.state.tracks.at(-1).launched,'launch while playing');
  TC.stop();check(!TC.state.playing&&TC.position()===0,'stop/reset');
  const demo=await bounce();
  check(rms(demo)>100&&Math.abs(demo.length/96000-32*60/124)<.001,'demo length and energy');
  const kick=TC.state.tracks[0];TC.update(kick.id,{solo:true,repeats:1});
  for(const t of TC.state.tracks.slice(1))TC.remove(t.id);
  await bounce();
  const input=new File([last],'kick-124bpm.wav');
  TC.newProject();
  const timeline=document.querySelector('#tl');
  if(timeline){
    const transfer=new DataTransfer();transfer.items.add(input);
    timeline.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:transfer,clientX:timeline.getBoundingClientRect().left}));
    for(let i=0;i<100&&TC.state.busy;i++)await wait(25);
    check(document.querySelectorAll('#lanes .clip').length===1,'drop file on timeline');
  }else await TC.importFiles([input]);
  let t=TC.state.tracks[0];
  check(t?.length===4&&t.peaks.some(p=>p>.9),'decode WAV and detect beats');
  TC.update(t.id,{start:1,repeats:2,pan:-1});
  let a=await bounce();
  check(rms(a,1)<1&&rms(a)>100&&rms(a.slice(0,45000))===0,'pan, placement and repeat '+[rms(a,1),rms(a),rms(a.slice(0,45000)),t.start,a.length]);
  TC.addDevice(t.id,'filter');const d=t.devices[0];
  TC.setDevice(t.id,d.id,{cutoff:30});
  const filtered=await bounce();
  check(rms(filtered)<rms(a)*.6,'filter attenuates');
  TC.setDevice(t.id,d.id,{enabled:false});
  check(Math.abs(rms(await bounce())-rms(a))<1,'bypass');
  TC.update(t.id,{mute:true});check(rms(await bounce())===0,'mute');
  TC.update(t.id,{mute:false,volume:.375});check(Math.abs(rms(await bounce())/rms(a)-.5)<.005,'fader gain');
  TC.duplicate(t.id);TC.update(t.id,{solo:true});TC.setMaster(.42);
  check(Math.abs(rms(await bounce())/rms(a)-.25)<.005,'solo and main gain');
  TC.setBpm(100);TC.addDevice(t.id,'delay');TC.addDevice(t.id,'drive');
  const before=await bounce();check(before.length===Math.round(9*.6*48000)*2,'tempo and repeats');
  TC.save();const project=last;TC.newProject();await TC.open(project);
  check(TC.state.tracks.length===2&&TC.state.tracks[0].devices.length===3,'reload embedded audio and devices');
  const after=await bounce();check(after.length===before.length&&after.every((x,i)=>x===before[i]),'identical WAV samples after reload');
  await TC.open(project.slice(0,150));check(TC.state.tracks.length===2&&!!TC.state.message,'reject truncated project atomically');
  await TC.importFiles([new File(['bad'],'bad.wav')]);check(TC.state.tracks.length===2&&TC.state.message.includes('decode'),'reject invalid audio');
  TC.setLoop(false);TC.seek(TC.state.beats-.2);await TC.play();await wait(400);
  check(!TC.state.playing,'single pass reaches end');
  TC.setLoop(true);TC.seek(TC.state.beats-.2);await TC.play();await wait(400);
  check(TC.state.playing&&TC.position()<1,'loop wraps');TC.stop();
  return checks;
}
