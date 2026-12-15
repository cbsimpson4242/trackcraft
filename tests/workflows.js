// SPDX-License-Identifier: GPL-3.0-or-later
// Executed inside a throwaway Chromium profile by check.mjs.
(async()=>{
  const log=[],tick=ms=>new Promise(r=>setTimeout(r,ms));
  function check(ok,label){
    if(!ok)throw Error(label+' · '+TC.state.message);
    log.push(label);
  }
  let blob;
  window.confirm=()=>true;
  URL.createObjectURL=x=>{blob=x;return 'blob:local'};
  HTMLAnchorElement.prototype.click=()=>{};
  const track=()=>TC.state.tracks.find(t=>t.id===TC.state.selected);
  const clip=()=>track().clips.find(x=>x.id===TC.state.clipId);
  function tone(){
    const n=96000,b=new ArrayBuffer(44+n*2),v=new DataView(b);
    const tag=(p,s)=>[...s].forEach((c,i)=>v.setUint8(p+i,c.charCodeAt(0)));
    tag(0,'RIFF');tag(8,'WAVEfmt ');tag(36,'data');
    for(const [p,value] of [[4,b.byteLength-8],[16,16],[24,48000],[28,96000],[40,n*2]])v.setUint32(p,value,true);
    for(const [p,value] of [[20,1],[22,1],[32,2],[34,16]])v.setUint16(p,value,true);
    for(let i=0;i<n;i++)v.setInt16(44+2*i,Math.round(8100*Math.sin(2*Math.PI*440*i/48000)),true);
    return new File([b],'Reference 120bpm.wav');
  }
  async function frequency(){
    blob=null;await TC.exportWav();
    const pcm=new Int16Array(await blob.arrayBuffer(),44);
    let positive=0;
    for(let i=2;i<pcm.length;i+=2)if(pcm[i]>0&&pcm[i-2]<=0)positive++;
    return positive*96000/pcm.length;
  }
  TC.newProject();TC.setBpm(120);await TC.importFiles([tone()]);
  TC.editClip(clip().id,{stretch:false});TC.update(track().id,{send:.7});
  TC.save();window.roomSession=blob;
  await TC.exportWav({bits:32});window.roomWav=blob;
  TC.newProject();TC.setBpm(100);await TC.importFiles([tone()]);
  const hz=await frequency();
  check(Math.abs(hz-440)<4,'120 → 100 BPM, measured '+hz.toFixed(2)+' Hz');
  TC.editClip(clip().id,{pitch:12});
  const shifted=await frequency();check(Math.abs(shifted-880)<6,'octave up, measured '+shifted.toFixed(2)+' Hz');
  TC.undo();check(clip().pitch===0,'undo edit');TC.redo();check(clip().pitch===12,'redo edit');
  TC.editClip(clip().id,{pitch:0,reverse:true,fadeIn:.25,fadeOut:.25});
  TC.seek(2);TC.split();check(track().clips.length===2&&clip().offset===2,'split with offset');
  TC.copy();TC.paste();TC.duplicateClip();check(track().clips.length===4,'copy and duplicate');
  TC.deleteClip();TC.undo();check(track().clips.length===4,'restore deleted clip');
  TC.addVersion('Alternate');TC.rename(track().id,'Variation');TC.switchVersion(0);
  check(track().name!=='Variation','variation independent of original');
  TC.mark('Drop');TC.setRange(1,3);TC.setAuto(track().id,[{beat:0,value:0},{beat:4,value:1}]);
  await TC.exportWav({bits:24,normalize:true,range:true});
  check(blob.size===44+57600*6,'range and 24-bit normalization');
  await TC.exportWav({bits:32});check(new DataView(await blob.arrayBuffer()).getUint16(20,true)===3,'float WAV');
  TC.setRange(null);TC.save();const stored=blob;TC.newProject();await TC.open(stored);
  check(TC.state.markers[0]?.name==='Drop'&&track().automation.length===2,'restore markers and automation');
  TC.switchVersion(1);check(track().name==='Variation','restore alternate');
  TC.newProject();TC.addInstrument('bass');TC.instrument(track().id,{notes:[{beat:0,note:40,velocity:.8,duration:.5}]});
  TC.exportMidi();check((await blob.slice(0,4).text())==='MThd','MIDI file output');
  TC.newProject();await TC.importMidi(blob);
  check(track()?.instrument?.notes[0].note===40,'MIDI import');
  for(const type of Object.keys(TC.params)){
    const t=track();TC.addDevice(t.id,type);const d=t.devices[0];
    TC.setDevice(t.id,d.id,{enabled:false});TC.setDevice(t.id,d.id,{enabled:true});
    await TC.exportWav();check(blob.type==='audio/wav'&&new Int16Array(await blob.arrayBuffer(),44).some(x=>Math.abs(x)>30),'audible '+type);
    TC.removeDevice(t.id,d.id);
  }
  TC.scanFolder([tone()]);const item=TC.state.library[0];TC.favorite(item.id);
  await TC.addSample(item.id);check(item.favorite&&TC.state.tracks.length===2,'sample indexing and placement');
  const id=track().id;await TC.importFiles([tone()],4,id);check(track().clips.length===2,'additional media on same track');
  TC.addInstrument('sampler');TC.instrument(track().id,{notes:[{beat:0,note:60,velocity:.7,duration:1}]});
  TC.save();const mixed=blob;window.exampleSession=mixed;TC.newProject();await TC.open(mixed);
  check(TC.state.tracks[2]?.instrument.sample.duration>1.9,'sampler source persists');
  await TC.exportWav({stems:true});window.stemsBlob=blob;
  check(blob.type==='application/zip','stem ZIP');
  TC.rename(track().id,'Recover me');await tick(2400);
  check(TC.state.recovery,'autosave completed');
  TC.newProject();await TC.recover();check(TC.state.tracks.at(-1)?.name==='Recover me','recover unsaved edit');
  TC.rename(track().id,'Newer mix');await tick(2300);
  await TC.recover(true);check(track().name==='Recover me','previous autosave kept');
  await TC.recover();check(track().name==='Newer mix','recent autosave kept');
  const before=TC.state.tracks.length;
  await TC.record();await tick(470);await TC.record();
  for(let i=0;i<75&&TC.state.tracks.length===before;i++)await tick(40);
  check(TC.state.tracks.length===before+1&&TC.state.tracks.at(-1).buffer.duration>.1,'capture simulated microphone');
  TC.newProject();await TC.importFiles([tone()]);TC.setRange(0,1);
  TC.capturePerformance();await tick(260);TC.launch(track().id);await tick(750);TC.stop();
  check(TC.state.versions.length===2&&track().clips.length>=2,'loop performance recorded as clips');
  TC.switchVersion(0);check(track().clips.length===1,'original after capture');
  await TC.bounce();check(TC.state.tracks.length===2&&TC.state.tracks[0].mute,'non-destructive bounce');
  TC.select(TC.state.tracks[0].id);TC.editClip(clip().id,{duration:3});
  TC.duplicateClip();TC.editClip(clip().id,{start:2});TC.autoCrossfade();
  check(clip().fadeIn===1&&track().clips[0].fadeOut===1,'overlap crossfade');
  TC.newProject();TC.addInstrument('synth');
  TC.instrument(track().id,{notes:[{beat:.22,note:65,duration:1,velocity:.7}]});TC.processNotes('quantize');
  check(track().instrument.notes[0].beat===.25,'MIDI quantization');
  TC.newProject();TC.demo();TC.mark('Opening');TC.seek(8);TC.mark('Bass enters');TC.seek(16);TC.mark('Lead enters');TC.stop();
  TC.setAuto(TC.state.tracks[7].id,[{beat:16,value:.1},{beat:28,value:1}]);
  TC.addInstrument('drums');
  TC.instrument(track().id,{beats:8,notes:Array.from({length:8},(_,i)=>({beat:i+.25,note:42,velocity:i%2?.18:.32,duration:.1}))});
  TC.update(track().id,{repeats:4});
  TC.save();window.songProject=blob;
  await TC.exportWav({bits:24,normalize:true});window.songWav=blob;
  check(blob.size>4000000,'arranged song demo with MIDI drums and automation');
  const port=new EventTarget();
  Object.defineProperty(navigator,'requestMIDIAccess',{configurable:true,value:async()=>({inputs:new Map([['port',port]])})});
  const send=(n,v,op=176)=>port.dispatchEvent(Object.assign(new Event('midimessage'),{data:[op,n,v]}));
  const mappingId=track().id;
  TC.update(mappingId,{volume:.75});await TC.learnControl();send(7,1);send(7,30);
  check(track().volume===.75,'MIDI fader waits for pickup');
  send(7,65);send(7,127);check(track().volume===1.5,'MIDI pickup and fader range');
  TC.update(mappingId,{mute:false});await TC.learnControl();send(42,127,144);send(42,0,144);send(42,127,144);
  check(track().mute,'MIDI button mapping');
  TC.resetControls();send(42,127,144);check(track().mute,'disconnect controller');
  const media=navigator.mediaDevices;
  const sink=Object.getOwnPropertyDescriptor(AudioContext.prototype,'sinkId');
  const setSink=AudioContext.prototype.setSinkId;
  const sinks=new WeakMap();
  Object.defineProperty(media,'enumerateDevices',{configurable:true,value:async()=>[
    {kind:'audiooutput',groupId:'a',deviceId:'default'},
    {kind:'audiooutput',groupId:'a',deviceId:'a'},
    {kind:'audiooutput',groupId:'b',deviceId:'b'}]});
  Object.defineProperty(AudioContext.prototype,'sinkId',{configurable:true,get(){return sinks.get(this)||''}});
  AudioContext.prototype.setSinkId=async function(id){sinks.set(this,id)};
  await TC.cueOutput('a');check(!TC.state.audio.cue,'refuse duplicate cue route');
  await TC.cueOutput();check(TC.state.audio.cue==='b','separate audition output');
  await TC.preview(idForPreview());check(TC.previewId===idForPreview(),'cue preview');
  function idForPreview(){return TC.state.tracks[0].id}
  media.dispatchEvent(new Event('devicechange'));await TC.preview(idForPreview());
  check(!TC.previewId&&TC.state.message.includes('disconnected'),'cue loss blocks audition');
  await TC.cueOutput('');check(!TC.state.audio.cue,'explicit main restore');
  delete media.enumerateDevices;
  delete AudioContext.prototype.sinkId;
  if(sink)Object.defineProperty(AudioContext.prototype,'sinkId',sink);
  AudioContext.prototype.setSinkId=setSink;
  return log;
})()
