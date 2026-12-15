// TrackCraft — SPDX-License-Identifier: GPL-3.0-or-later
// The session is expressed in beats. Times passed to Web Audio are seconds.
(() => {
'use strict';
const $audio = window.AudioContext;
const colors = ['#ff7758','#ffa943','#ffcf54','#b1db58','#41d897','#34c8d4','#579eff','#9486ff','#ca80ff','#fc76ba'];
const param = (label,min,max,step,unit,value) => ({label,min,max,step,unit,default:value});
const params = {
  filter:{cutoff:param('Cutoff',30,20000,1,'Hz',2400), resonance:param('Resonance',-6,16,.1,'dB',1)},
  drive:{drive:param('Drive',0,24,.1,'dB',5),output:param('Output',-24,3,.1,'dB',-4)},
  delay:{time:param('Time',.0625,2,.0625,'beats',.75),feedback:param('Feedback',0,85,1,'%',32),mix:param('Mix',0,100,1,'%',24)}
};
const clamp = (n,lo,hi) => Math.max(lo,Math.min(hi,Number.isFinite(+n)?+n:lo));
const uid = (()=>{let n=0; return ()=> 'tc'+(++n)})();
const seconds = bpm=>60/bpm;
const MAX_SECONDS=600, MAX_AUDIO=256*1024*1024;
function device(type,values={},enabled=true){
  if(!Object.hasOwn(params,type)) throw Error('Unknown device');
  const settings={};
  for(const [key,p] of Object.entries(params[type])) settings[key]=clamp(values[key]??p.default,p.min,p.max);
  return {id:uid(),type,enabled:!!enabled,params:settings};
}
function waveform(buffer) {
  const bins=Array(512).fill(0);
  for(let c=0;c<buffer.numberOfChannels;c++){
    const data=buffer.getChannelData(c);
    for(let i=0;i<data.length;i++){
      const b=Math.floor(i*512/data.length);
      bins[b]=Math.max(bins[b],Math.abs(data[i]));
    }
  }
  const peak=Math.max(.001,...bins);
  return bins.map(x=>x/peak);
}
function track(buffer,name,index,length,opts={}) {
  return {id:uid(),name:String(name).slice(0,90),color:colors[index%colors.length],
    buffer,peaks:waveform(buffer),start:0,length,repeats:1,volume:.75,pan:0,
    solo:false,mute:false,launched:false,devices:[],...opts};
}
function session(name='Untitled',bpm=124,tracks=[]){
  return {name,bpm,tracks,playing:false,loop:true,master:.84,beats:16,selected:tracks[0]?.id??null,busy:'',message:''};
}
// An original eight-part house loop. Fixed seed, no downloaded samples.
function nightFerry(){
  const bpm=124, spb=seconds(bpm), sr=44100, tau=2*Math.PI;
  let seed=719;
  function noise(){seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed/2147483648-1}
  const specs=[
    ['Kick',4,0,8,.81,0,[device('drive',{drive:2,output:-3})]],
    ['Bass',8,0,4,.73,0,[device('filter',{cutoff:760}),device('drive')]],
    ['Sub',8,8,3,.49,0,[]],
    ['Hats Loop',4,0,8,.62,.23,[device('filter',{cutoff:14200})]],
    ['Perc Loop',8,8,3,.54,-.31,[device('filter',{cutoff:6400}),device('delay')]],
    ['Clap',4,0,8,.7,.04,[device('delay',{mix:10})]],
    ['Chord Stab',16,0,2,.62,-.16,[device('filter',{cutoff:3200}),device('delay')]],
    ['Lead Arp',16,16,1,.54,.18,[device('filter',{cutoff:5800}),device('delay',{mix:31})]]
  ];
  const roots=[41,37,44,39];
  const tracks=specs.map(([name,len,start,repeats,volume,pan,devices],i)=>{
    const b=new AudioBuffer({length:Math.round(len*spb*sr),sampleRate:sr,numberOfChannels:1});
    const data=b.getChannelData(0);
    function hit(beat,duration,func){
      const from=Math.round(beat*spb*sr),count=Math.min(data.length-from,Math.round(duration*sr));
      for(let j=0;j<count;j++)
        data[j+from]+=func(j/sr)*Math.min(1,j/70,(count-j)/240);
    }
    function tone(beat,note,duration,level,decay,harmonics=0){
      const w=tau*440*2**((note-69)/12);
      hit(beat,duration,t=>level*Math.exp(-decay*t)*(Math.sin(w*t)+harmonics*(Math.sin(2*w*t)+.48*Math.sin(3*w*t))));
    }
    for(let k=0;k<len;k++){
      const root=roots[Math.floor(k/4)%4];
      switch(i){
        case 0: hit(k,.42,t=>.62*Math.sin(tau*(49*t+2.2*(1-Math.exp(-43*t))))*Math.exp(-9*t)+.08*noise()*Math.exp(-230*t)); break;
        case 1: tone(k+.5,root+(k%4===3?7:0),.225,.22,8,.5);if(k%4===2)tone(k+.8,root+12,.09,.10,22);break;
        case 2: tone(k+.26,root-12,.34,.26,3.8);break;
        case 3: {
          let last=0;
          for(const n of [.25,.5,.75])hit(k+n,n===.5?.175:.059,t=>{const a=noise(),v=a-last;last=a;return v*(n===.5?.106:.043)*Math.exp(-t*(n===.5?24:77))});
          break;
        }
        case 4: if(k%4!==1)hit(k+(k%2?.75:.375),.12,t=>(.23*Math.sin(tau*(k%2?610:460)*t)+.11*noise())*Math.exp(-34*t));break;
        case 5: if(k%2)for(const off of [0,.024,.052])hit(k+off,.17,t=>.135*(noise()+.27*Math.sin(tau*940*t))*Math.exp(-t*(off===.052?21:63)));break;
        case 6: if(!(k%2))for(const n of [0,k<4?3:4,7,14])tone(k+.25,root+12+n,.67,.077,4.9,.34);break;
        case 7: for(let j=0;j<2;j++)tone(k+j*.5,root+24+[7,12,14,12,7,0,7,12][(k%4)*2+j],.198,.13,13,.23);break;
      }
    }
    return track(b,name,i,len,{start,repeats,volume,pan,devices});
  });
  const s=session('Night Ferry',bpm,tracks);s.selected=tracks[1].id;return s;
}
let state=nightFerry(), dirty=false;
const listeners=new Set();
function emit(kind='render'){for(const f of listeners) f(kind)}
function status(text){state.message=text;emit('status')}
function get(id){return state.tracks.find(t=>t.id===id)}
function endBeat(s){
  return Math.max(s.tracks.length?0:16,...s.tracks.map(t=>t.start+t.length*t.repeats));
}
function recalc(s){s.beats=Math.max(.01,endBeat(s))}
recalc(state);
let ctx,live,anchor=0,cursor=0,timer,previewSource,previewGain,previewId,playPending=false;
function clock(){
  return ctx??=new $audio({latencyHint:'interactive'});
}
function position(){
  if(!state.playing)return cursor;
  const beat=Math.max(0,(ctx.currentTime-anchor)/seconds(state.bpm));
  return state.loop?beat%state.beats:Math.min(state.beats,beat);
}
const db=n=>10**(n/20);
const curve=Float32Array.from({length:4097},(_,i)=>Math.tanh((i-2048)/2048));
function set(p,v,c,now){
  if(now)p.value=v;
  else p.setTargetAtTime(v,c.currentTime,.008);
}
function effect(c,d,bpm){
  const input=c.createGain(),output=c.createGain(),dry=c.createGain(),wet=c.createGain();
  input.connect(dry).connect(output);wet.connect(output);
  let configure;
  if(d.type==='filter'){
    const f=c.createBiquadFilter();f.type='lowpass';input.connect(f).connect(wet);
    configure=(p,now)=>{set(f.frequency,Math.min(c.sampleRate*.49,p.cutoff),c,now);set(f.Q,p.resonance,c,now)};
  }else if(d.type==='drive'){
    const pre=c.createGain(),shape=c.createWaveShaper(),post=c.createGain();
    shape.curve=curve;shape.oversample='2x';input.connect(pre).connect(shape).connect(post).connect(wet);
    configure=(p,now)=>{set(pre.gain,db(p.drive),c,now);set(post.gain,db(p.output),c,now)};
  }else{
    const dl=c.createDelay(4),fb=c.createGain();
    input.connect(dl).connect(wet);dl.connect(fb).connect(dl);
    configure=(p,now)=>{set(dl.delayTime,p.time*seconds(bpm),c,now);set(fb.gain,p.feedback/100,c,now)};
  }
  function update(now=false){
    const mix=d.enabled?(d.type==='delay'?d.params.mix/100:1):0;
    set(wet.gain,mix,c,now);set(dry.gain,1-mix,c,now);configure(d.params,now);
  }
  update(true);return {input,output,update};
}
function graph(c,s,offline=false){
  const master=c.createGain(), meters=new Map(),tracks=new Map();
  const nodes=[],sources=new Set();
  function meter(out,id,channel=0){
    if(offline)return;
    const a=c.createAnalyser();a.fftSize=1024;out.connect(a,channel);
    meters.set(id,{a,data:new Float32Array(a.fftSize)});
  }
  if(!offline){
    const stereo=c.createChannelSplitter(2);
    master.connect(stereo);
    meter(stereo,'masterL',0);meter(stereo,'masterR',1);
  }
  master.connect(c.destination);
  for(const t of s.tracks){
    const input=c.createGain(),vol=c.createGain(),pan=c.createStereoPanner(),fx=new Map();
    let last=input;
    for(const d of t.devices){
      const e=effect(c,d,s.bpm);fx.set(d.id,e);last.connect(e.input);last=e.output;
    }
    last.connect(pan).connect(vol).connect(master);meter(vol,t.id);
    tracks.set(t.id,{input,vol,pan,fx});
    nodes.push(input,vol,pan,...Array.from(fx.values()).flatMap(e=>[e.input,e.output]));
  }
  function mix(now=false){
    const solo=s.tracks.some(t=>t.solo);
    set(master.gain,s.master,c,now);
    for(const t of s.tracks){
      const ch=tracks.get(t.id);if(!ch)continue;
      set(ch.vol.gain,t.mute||(solo&&!t.solo)?0:t.volume,c,now);
      set(ch.pan.pan,t.pan,c,now);
    }
  }
  mix(true);
  function schedule(t,at,offsetBeats,durationBeats){
    if(durationBeats<=1e-7)return;
    const src=c.createBufferSource(),spb=seconds(s.bpm);
    src.buffer=t.buffer;src.loop=true;
    src.playbackRate.value=t.buffer.duration/(t.length*spb);
    src.connect(tracks.get(t.id).input);
    src.start(at,(offsetBeats%t.length)/t.length*t.buffer.duration);
    src.stop(at+durationBeats*spb);
    sources.add(src);src.onended=()=>{sources.delete(src);src.disconnect()};
    return src;
  }
  function close(){
    for(const src of sources){src.stop();src.disconnect()}
    for(const n of nodes)n.disconnect();
    master.disconnect();meters.clear();
  }
  return {tracks,meters,mix,schedule,close};
}
function level(id){
  if(id===undefined)return Math.max(level("masterL"),level("masterR"));
  const m=live?.meters.get(id);
  if(!m)return 0;
  m.a.getFloatTimeDomainData(m.data);
  let peak=0;
  for(const sample of m.data)peak=Math.max(peak,Math.abs(sample));
  return Math.min(1,peak);
}
// Queue start/stop times on the audio clock, never on animation frames.
// One AudioBufferSource loops through all repeats of an arrangement clip.
const pending=new Map();
let queuedTo=0;
function pump(){
  if(!live)return;
  const len=state.beats,spb=seconds(state.bpm);
  const now=(ctx.currentTime-anchor)/spb;
  if(!state.loop&&now>=len){pause(true);return}
  const until=state.loop?now+1.25/spb:Math.min(len,now+1.25/spb);
  let from=Math.max(queuedTo,now);
  while(from<until-1e-8){
    const cycle=Math.floor((from+1e-8)/len)*len;
    const end=Math.min(cycle+len,until);
    for(const t of state.tracks){
      const ch=live.tracks.get(t.id);
      if(!ch)continue;
      const launch=pending.get(t.id);
      const at=Math.max(from,launch?.beat??0);
      if(at>=end)continue;
      const start=t.launched?(launch?.beat??0):cycle+t.start;
      const finish=t.launched?cycle+len:Math.min(cycle+len,start+t.length*t.repeats);
      const first=Math.max(start,at,ch.until??0);
      if(first<end&&first<finish-1e-8){
        const src=live.schedule(t,anchor+first*spb,first-start,finish-first);
        if(src){
          src.tcEnd=finish; (ch.active??=new Map()).set(src,first);
          src.addEventListener('ended',()=>ch.active.delete(src));
          ch.until=finish;
        }
      }
    }
    from=end;
  }
  queuedTo=until;
}
function silence(){
  clearInterval(timer);live?.close();live=null;pending.clear();
}
function restart(beat){
  silence();
  cursor=clamp(beat,0,state.beats);
  if(!state.playing)return;
  if(cursor>=state.beats)cursor=0;
  live=graph(ctx,state);queuedTo=cursor;
  anchor=ctx.currentTime+.014-cursor*seconds(state.bpm);
  pump();timer=setInterval(pump,70);
}
function pause(reset=false){
  playPending=false;
  cursor=reset?0:position();state.playing=false;
  silence();if(reset){if(previewId)state.message='';for(const t of state.tracks)t.launched=false;stopPreview();emit()}
  emit('transport');
}
async function play(){
  if(state.playing||playPending){pause();return}
  if(state.busy)return;
  if(!state.tracks.length){status('Import an audio file to start');return}
  try{
    playPending=true;
    await clock().resume();
    if(!playPending)return;
    playPending=false;stopPreview();state.playing=true;
    restart(cursor);emit('transport');status('');
  }catch(e){pause(true);status('Playback failed · '+e.message)}
}
function launch(id){
  const t=get(id);if(!t)return;
  t.launched=!t.launched;
  if(!state.playing){emit();if(t.launched){cursor=0;play()}return}
  const spb=seconds(state.bpm),beat=Math.ceil((ctx.currentTime+.03-anchor)/spb);
  const ch=live.tracks.get(id);
  for(const [source,start] of ch.active??[]){
    if(start>=beat) source.stop();
    else if(source.tcEnd>beat){source.stop(anchor+beat*spb);source.tcEnd=beat}
  }
  pending.set(id,{beat});ch.until=beat;queuedTo=Math.min(queuedTo,beat);
  pump();emit();
}
function stopPreview(){
  if(previewSource){previewSource.onended=null;previewSource.stop();previewSource.disconnect();previewSource=null}
  previewGain?.disconnect();previewGain=null;previewId=null;
}
async function preview(id){
  const old=previewId;stopPreview();
  const t=get(id);
  if(!t||id===old){status('');return}
  try{
    const c=clock();previewId=id;await c.resume();if(previewId!==id)return;
    const a=c.createBufferSource(),gain=c.createGain();
    a.buffer=t.buffer;gain.gain.value=Math.min(.45,state.master*.5);
    a.connect(gain).connect(c.destination);previewSource=a;previewGain=gain;
    a.onended=()=>{if(a===previewSource){previewId=null;previewSource=null;gain.disconnect();previewGain=null;status('')}};
    a.start();status('Auditioning · '+t.name);
  }catch(e){status(e.message)}
}
function edit(fn){
  const pos=position();fn();dirty=true;recalc(state);
  if(!state.tracks.length)pause(true);
  restart(pos);emit();
}
function update(id,patch){
  const t=get(id);if(!t)return;
  for(const k of ['mute','solo'])if(k in patch)t[k]=!!patch[k];
  if('volume' in patch)t.volume=clamp(patch.volume,0,1.5);
  if('pan' in patch)t.pan=clamp(patch.pan,-1,1);
  if('start' in patch||'repeats' in patch){
    edit(()=>{
      if('start' in patch)t.start=clamp(patch.start,0,4096);
      if('repeats' in patch)t.repeats=Math.round(clamp(patch.repeats,1,64));
    });return;
  }
  dirty=true;live?.mix();emit('value');
}
function setDevice(id,did,patch){
  const d=get(id)?.devices.find(x=>x.id===did);if(!d)return;
  if('enabled' in patch)d.enabled=!!patch.enabled;
  for(const [key,p] of Object.entries(params[d.type]))if(key in patch)d.params[key]=clamp(patch[key],p.min,p.max);
  dirty=true;live?.tracks.get(id)?.fx.get(did)?.update();emit('value');
}
function addDevice(id,type){
  const t=get(id);if(!t||!Object.hasOwn(params,type))return;
  if(t.devices.length>=12){status('Maximum 12 devices per track');return}
  edit(()=>t.devices.push(device(type)));
}
function removeDevice(id,did){
  const t=get(id);if(t)edit(()=>t.devices=t.devices.filter(x=>x.id!==did));
}
function duplicate(id){
  const t=get(id);if(!t)return;
  if(state.tracks.length>=48){status('Maximum 48 tracks');return}
  const copy={...t,id:uid(),start:0,solo:false,mute:false,launched:false,repeats:1,
    devices:t.devices.map(d=>device(d.type,d.params,d.enabled))};
  edit(()=>{state.tracks.push(copy);state.selected=copy.id});
}
function remove(id){
  if(!get(id))return;
  if(previewId===id)stopPreview();
  edit(()=>{
    state.tracks=state.tracks.filter(t=>t.id!==id);
    if(state.selected===id)state.selected=state.tracks[0]?.id??null;
  });
}
// Detect regular loop lengths near project tempo. Long recordings and
// unmatched one-shots retain their natural duration at the import tempo.
function beatsFor(file,duration,bpm){
  const hint=file.name.match(/(?:^|[^0-9])(\d{2,3}(?:\.\d+)?)\s*[-_ ]?bpm/i);
  const sourceBpm=hint&&+hint[1]>=40&&+hint[1]<=240?+hint[1]:bpm;
  const n=duration*sourceBpm/60;
  const nearest=2**Math.round(Math.log2(n));
  return nearest>=1&&nearest<=64&&Math.abs(n-nearest)/nearest<(hint ? .01 : .045)?nearest:n;
}
function bytes(b){return 4*b.numberOfChannels*b.length}
async function task(label,fn){
  if(state.busy)return;
  state.busy=label;status('');
  try{await fn()}catch(e){status(e.message||'Unable to finish this action')}
  finally{state.busy='';emit('status')}
}
function importFiles(files,startBeat=0){
  const list=Array.from(files);
  if(!list.length)return;
  if(list.length===1&&/\.trackcraft$/i.test(list[0].name))return openProject(list[0]);
  return task('Importing audio',async()=>{
    if(list.length+state.tracks.length>48)throw Error('Up to 48 tracks per session');
    const result=[];let usage=Array.from(new Set(state.tracks.map(t=>t.buffer))).reduce((n,b)=>n+bytes(b),0);
    for(const file of list){
      if(!file.size||file.size>MAX_AUDIO)throw Error('Empty or oversized file · '+file.name);
      let b;
      try{b=await clock().decodeAudioData(await file.arrayBuffer())}
      catch{throw Error('Cannot decode '+file.name+' · try a PCM WAV file')}
      usage+=bytes(b);
      if(usage>MAX_AUDIO||b.duration>MAX_SECONDS||b.numberOfChannels>2||b.duration<.025)
        throw Error('Use mono/stereo audio, 25 ms to 10 min, up to 256 MiB decoded per project');
      for(let ch=0;ch<b.numberOfChannels;ch++){
        const samples=b.getChannelData(ch);
        for(let i=0;i<samples.length;i++){
          if(!Number.isFinite(samples[i])||Math.abs(samples[i])>128)throw Error('Invalid audio samples');
        }
      }
      result.push(track(b,file.name.replace(/\.[^.]+$/,''),state.tracks.length+result.length,
        beatsFor(file,b.duration,state.bpm),{start:clamp(startBeat,0,4096)}));
    }
    edit(()=>{
      if(!state.tracks.length)state.name=result[0].name;
      state.tracks.push(...result);state.selected=result[0].id;
    });
    status('Imported '+result.length+' · '+result[0].name);
  });
}
function confirmReplace(){
  return !state.busy&&(!dirty||confirm('Replace this session? Unsaved changes will be lost.'));
}
function replace(s){
  pause(true);state=s;dirty=false;recalc(s);emit();
}
function download(blob,extension){
  const url=URL.createObjectURL(blob),a=document.createElement('a');
  a.href=url;a.download=(state.name.replace(/[^a-z0-9 _.-]/ig,'_').slice(0,80)||'Mix')+extension;
  document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(url),30000);
}
// A bounded UTF-8 manifest followed by planar Float32LE audio. The manifest
// references each unique source once, even after making multiple copies.
function pack(){
  const {name,bpm,loop,master}=state;
  const sources=[],parts=[],ids=new Map();
  const tracks=state.tracks.map(t=>{
    const {buffer,peaks,launched,id,...meta}=t;
    if(!ids.has(buffer)){
      ids.set(buffer,sources.length);
      sources.push({channels:buffer.numberOfChannels,rate:buffer.sampleRate,frames:buffer.length});
      for(let ch=0;ch<buffer.numberOfChannels;ch++)parts.push(buffer.getChannelData(ch));
    }
    return {...meta,source:ids.get(buffer)};
  });
  const manifest=new TextEncoder().encode(JSON.stringify({name,bpm,loop,master,sources,tracks}));
  const len=new DataView(new ArrayBuffer(4));len.setUint32(0,manifest.length,true);
  return new Blob(['TRKCRF01',len,manifest,...parts],{type:'application/octet-stream'});
}
function valid(test){if(!test)throw Error('Invalid or unsupported TrackCraft project')}
function number(n,min,max){valid(Number.isFinite(n)&&n>=min&&n<=max);return n}
function int(n,min,max){valid(Number.isInteger(n));return number(n,min,max)}
function readName(name){valid(typeof name==='string'&&name.length<=100);return name}
async function unpack(file){
  valid(file.size>=12&&file.size<=MAX_AUDIO+1048588);
  const header=await file.slice(0,12).arrayBuffer();
  valid(new TextDecoder().decode(header.slice(0,8))==='TRKCRF01');
  const len=int(new DataView(header).getUint32(8,true),1,1048576);
  const obj=JSON.parse(await file.slice(12,12+len).text());
  valid(Array.isArray(obj.sources)&&obj.sources.length<=48&&Array.isArray(obj.tracks)&&obj.tracks.length<=48);
  const s=session(readName(obj.name),number(obj.bpm,40,240));s.loop=!!obj.loop;s.master=number(obj.master,0,1.5);
  const buffers=[];let offset=12+len;
  for(const src of obj.sources){
    const sampleRate=number(src.rate,8000,192000),channels=int(src.channels,1,2);
    const frames=int(src.frames,1,sampleRate*MAX_SECONDS);
    valid(offset+frames*4*channels<=file.size);
    const buf=new AudioBuffer({sampleRate,length:frames,numberOfChannels:channels});
    for(let ch=0;ch<channels;ch++){
      const data=new Float32Array(await file.slice(offset,offset+frames*4).arrayBuffer());
      for(let i=0;i<data.length;i++)valid(Number.isFinite(data[i])&&Math.abs(data[i])<=128);
      buf.copyToChannel(data,ch);offset+=4*frames;
    }
    buffers.push(buf);
  }
  valid(offset===file.size);
  s.tracks=obj.tracks.map((t,i)=>{
    valid(Array.isArray(t.devices)&&t.devices.length<=12&&typeof t.color==='string'&&/^#[0-9a-f]{6}$/i.test(t.color));
    const b=buffers[int(t.source,0,buffers.length-1)];
    const length=number(t.length,.01,2400);
    valid(length>=b.duration*.5&&length<=b.duration*5);
    return track(b,readName(t.name),i,length,{
      color:t.color,volume:number(t.volume,0,1.5),pan:number(t.pan,-1,1),mute:!!t.mute,solo:!!t.solo,
      start:number(t.start,0,4096),repeats:int(t.repeats,1,64),
      devices:t.devices.map(d=>{valid(typeof d.type==='string'&&d.params&&typeof d.params==='object');return device(d.type,d.params,d.enabled)})
    });
  });
  s.selected=s.tracks[0]?.id??null;recalc(s);return s;
}
function openProject(file){
  if(!file||!confirmReplace())return;
  return task('Opening project',async()=>{
    const next=await unpack(file);replace(next);status('Opened '+state.name);
  });
}
function save(){
  if(state.busy)return;
  try{download(pack(),'.trackcraft');dirty=false;status('Project download requested · includes source audio')}
  catch(e){status(e.message)}
}
async function render(s){
  const spb=seconds(s.bpm),duration=s.beats*spb,rate=48000;
  if(duration>MAX_SECONDS)throw Error('Export limit is 10 minutes');
  const c=new OfflineAudioContext(2,Math.round(duration*rate),rate);
  const g=graph(c,s,true);
  for(const t of s.tracks)g.schedule(t,t.start*spb,0,t.length*t.repeats);
  return await c.startRendering();
}
function wav(buffer){
  const data=new DataView(new ArrayBuffer(44+buffer.length*4));
  function tag(pos,text){for(let i=0;i<text.length;i++)data.setUint8(pos+i,text.charCodeAt(i))}
  tag(0,'RIFF');data.setUint32(4,data.byteLength-8,true);tag(8,'WAVEfmt ');
  data.setUint32(16,16,true);data.setUint16(20,1,true);data.setUint16(22,2,true);
  data.setUint32(24,buffer.sampleRate,true);data.setUint32(28,buffer.sampleRate*4,true);
  data.setUint16(32,4,true);data.setUint16(34,16,true);tag(36,'data');data.setUint32(40,data.byteLength-44,true);
  for(let ch=0;ch<2;ch++){
    const samples=buffer.getChannelData(ch);
    for(let i=0;i<samples.length;i++)data.setInt16(44+4*i+2*ch,Math.round(clamp(samples[i],-1,1)*32767),true);
  }
  return new Blob([data],{type:'audio/wav'});
}
function exportWav(){
  if(!state.tracks.length){status('Add audio to export');return}
  return task('Rendering arrangement',async()=>{
    const b=await render(state);download(wav(b),'.wav');status('Arrangement exported · stereo WAV · 48 kHz');
  });
}
window.TC={
  get state(){return state},get previewId(){return previewId},params,position,level,play,stop:()=>pause(true),
  subscribe(fn){listeners.add(fn);return ()=>listeners.delete(fn)},
  seek(beat){restart(beat);emit('transport')},
  setBpm(n){if(Number.isFinite(+n)&&+n>0)edit(()=>state.bpm=clamp(n,40,240))},
  setLoop(on){const p=position();state.loop=!!on;dirty=true;restart(p);emit('transport')},
  setMaster(n){state.master=clamp(n,0,1.5);if(previewGain)set(previewGain.gain,Math.min(.45,state.master*.5),ctx,false);dirty=true;live?.mix();emit('value')},
  select(id){if(get(id)){state.selected=id;emit()}},
  update,addDevice,removeDevice,setDevice,remove,duplicate,launch,preview,importFiles,save,open:openProject,exportWav,
  newProject(){if(confirmReplace())replace(session())},
  demo(){if(confirmReplace())replace(nightFerry())}
};
window.addEventListener('keydown',e=>{
  if(e.ctrlKey||e.metaKey||e.altKey||e.repeat||e.target.isContentEditable||e.target.matches('input:not([type=range]),select,textarea'))return;
  if(e.code==='Space'){e.preventDefault();play()}
  if(e.code==='Home'){e.preventDefault();window.TC.seek(0)}
});
window.addEventListener('beforeunload',e=>{if(dirty){e.preventDefault();e.returnValue=''}});
})();
