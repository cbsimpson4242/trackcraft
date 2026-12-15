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
function clipFrom(t,extra={}){
  return {id:uid(),name:t.name,buffer:t.buffer,peaks:t.peaks,color:t.color,
    start:t.start,length:t.length,duration:t.length,offset:0,repeats:t.repeats,
    gain:1,fadeIn:0,fadeOut:0,reverse:false,pitch:0,stretch:true,analysis:null,...extra};
}
function initTrack(t){
  t.clips??=[clipFrom(t)];t.send??=0;t.phase??=false;t.mono??=false;t.automation??=[];
  return t;
}
function init(s){
  s.tracks.forEach(initTrack);
  Object.assign(s,{version:0,versions:['Original'],alternates:[],markers:[],range:null,click:false,library:[],
    audio:{input:'',output:''},recording:false,midiRecording:false,recovery:false,canUndo:false,canRedo:false});
  recalc(s);
  return s;
}
const listeners=new Set(),past=[],future=[];
let dirty=false, lastUndo='', lastTime=0, saving, recovery=false;
let state=init(nightFerry());
function emit(kind='render'){
  state.canUndo=!!past.length;state.canRedo=!!future.length;state.recovery=recovery;
  for(const f of listeners)f(kind);
}
function status(text){state.message=text;emit('status')}
function get(id){return state.tracks.find(t=>t.id===id)}
function findClip(id=state.clipId){
  for(const t of state.tracks){const clip=t.clips.find(x=>x.id===id);if(clip)return {t,clip}}
  return {};
}
function primary(t){
  const a=t.clips[0];if(!a)return;
  for(const k of ['start','length','repeats','peaks','buffer'])t[k]=a[k];
}
function recalc(s){
  let end=s.tracks.length ? .01 : 16;
  for(const t of s.tracks){
    initTrack(t);primary(t);
    for(const x of t.clips)end=Math.max(end,x.start+x.duration*x.repeats);
  }
  s.beats=end;
  if(s.range&&(s.range[0]>=end||s.range[1]>end))s.range=null;
  const st=s.tracks.find(t=>t.id===s.selected)??s.tracks[0];
  s.selected=st?.id??null;
  if(!st?.clips.some(x=>x.id===s.clipId))s.clipId=st?.clips[0]?.id??null;
}
function copyTrack(t){
  return {...t,launched:false,clips:t.clips.map(x=>({...x})),devices:structuredClone(t.devices),
    instrument:t.instrument?{...t.instrument,notes:structuredClone(t.instrument.notes)}:undefined,automation:structuredClone(t.automation)};
}
function arrangement(s){
  return {bpm:s.bpm,master:s.master,tracks:s.tracks.map(copyTrack),markers:structuredClone(s.markers),
    range:s.range?.slice()??null,selected:s.selected,clipId:s.clipId};
}
function snapshot(){
  return {...arrangement(state),name:state.name,loop:state.loop,versions:state.versions.slice(),
    version:state.version,alternates:state.alternates.slice()};
}
function checkpoint(key=''){
  const now=performance.now();
  if(!key||key!==lastUndo||now-lastTime>450){
    past.push(snapshot());if(past.length>64)past.shift();
  }
  lastUndo=key;lastTime=now;future.length=0;dirty=true;
  clearTimeout(saving);saving=setTimeout(autosave,1800);
}
function history(from,to){
  if(!from.length||state.recording||state.midiRecording||state.busy)return;
  const pos=position();to.push(snapshot());Object.assign(state,from.pop());
  lastUndo='';dirty=true;recalc(state);
  if(!state.tracks.length)pause(true);
  restart(pos);emit();clearTimeout(saving);saving=setTimeout(autosave,1800);
}
function updateVersion(idx){
  state.alternates[state.version]=arrangement(state);
  const branch=state.alternates[idx];
  if(branch)Object.assign(state,arrangement(branch));
  state.alternates[idx]=null;state.version=idx;
}
function addVersion(name){
  if(state.versions.length>=12)return status('Up to 12 arrangements');
  edit(()=>{state.versions.push(String(name||'Variation '+state.versions.length).slice(0,64));updateVersion(state.versions.length-1)});
}
function switchVersion(i){
  if(Number.isInteger(i)&&i>=0&&i<state.versions.length&&i!==state.version)edit(()=>updateVersion(i));
}
function database(){
  return new Promise((ok,no)=>{
    const req=indexedDB.open('trackcraft-sessions',1);
    req.onupgradeneeded=()=>req.result.createObjectStore('backups');
    req.onsuccess=()=>ok(req.result);req.onerror=()=>no(req.error);
  });
}
async function backupIO(blob,key="recent"){
  const databaseHandle=await database();
  try{
    return await new Promise((ok,no)=>{
      const tx=databaseHandle.transaction('backups',blob?'readwrite':'readonly');
      const store=tx.objectStore('backups');
      const req=store.get(key);
      if(blob)req.onsuccess=()=>{
        // Rotate the current and previous autosaves in a single transaction.
        // A failed write leaves both previous copies untouched.
        if(req.result)store.put(req.result,'previous');
        store.put(blob,'recent');
      };
      tx.oncomplete=()=>ok(req.result);tx.onabort=()=>no(tx.error);
    });
  }finally{databaseHandle.close()}
}
async function autosave(){
  try{
    if(!dirty)return;
    if(state.busy||state.recording){saving=setTimeout(autosave,1800);return}
    await backupIO(pack());recovery=true;emit('status');
  }catch{status('Autosave unavailable · use Save for a local copy')}
}
async function recover(previous=false){
  if(!confirmReplace())return;
  await task('Recovering project',async()=>{
    const data=await backupIO(null,previous===true?'previous':'recent');if(!data)throw Error('No recovery file');
    replace(await unpack(data));dirty=true;status('Recovered autosave · save a copy');
  });
}
backupIO().then(blob=>{recovery=!!blob;emit('status')}).catch(()=>{});

let ctx,live,anchor=0,cursor=0,timer,previewSource,previewGain,previewId,playPending=false;
function clock(){
  return ctx??=new $audio({latencyHint:'interactive'});
}
function position(){
  if(!state.playing)return cursor;
  const beat=Math.max(0,(ctx.currentTime-anchor)/seconds(state.bpm));
  return mappedBeat(beat);
}
const db=n=>10**(n/20);
const curve=Float32Array.from({length:4097},(_,i)=>Math.tanh((i-2048)/2048));
function set(p,v,c,now){
  if(now)p.value=v;
  else p.setTargetAtTime(v,c.currentTime,.008);
}
Object.assign(params,{
 eq:{low:param('Low',-18,18,.5,'dB',0),mid:param('Mid',-18,18,.5,'dB',0),high:param('High',-18,18,.5,'dB',0)},
 compressor:{threshold:param('Threshold',-60,0,1,'dB',-18),ratio:param('Ratio',1,20,.5,':1',4),attack:param('Attack',1,200,1,'ms',10),release:param('Release',20,900,10,'ms',180)},
 limiter:{threshold:param('Ceiling',-24,0,.5,'dB',-2)},
 reverb:{mix:param('Mix',0,100,1,'%',25),tone:param('Tone',500,16000,100,'Hz',5400)},
 chorus:{rate:param('Rate',.1,6,.1,'Hz',.8),depth:param('Depth',.1,10,.1,'ms',3),mix:param('Mix',0,100,1,'%',40)},
 flanger:{rate:param('Rate',.1,6,.1,'Hz',.3),depth:param('Depth',.1,4,.1,'ms',2),mix:param('Mix',0,100,1,'%',50)},
 phaser:{rate:param('Rate',.1,6,.1,'Hz',.4),depth:param('Depth',10,900,10,'Hz',630),mix:param('Mix',0,100,1,'%',50)},
 tremolo:{rate:param('Rate',.2,24,.1,'Hz',4),depth:param('Depth',0,100,1,'%',50)},
 width:{width:param('Width',0,200,1,'%',120)},
 crusher:{bits:param('Bits',2,16,1,'bit',6),mix:param('Mix',0,100,1,'%',60)}
});
const impulses=new WeakMap();
function room(c){
  const v=c.createConvolver();
  if(!impulses.has(c)){
    const size=Math.floor(c.sampleRate*1.8),ir=c.createBuffer(2,size,c.sampleRate);
    let seed=715;
    for(let ch=0;ch<2;ch++){
      const data=ir.getChannelData(ch);
      for(let i=0;i<size;i++){seed=Math.imul(seed,16807)>>>0;data[i]=(seed/2147483648-1)*(1-i/size)**3}
    }
    impulses.set(c,ir);
  }
  v.buffer=impulses.get(c);return v;
}

function effect(c,d,bpm){
  const input=c.createGain(),output=c.createGain(),dry=c.createGain(),wet=c.createGain();
  input.connect(dry).connect(output);wet.connect(output);
  let configure,dispose=()=>{};
  if(d.type==='filter'){
    const f=c.createBiquadFilter();f.type='lowpass';input.connect(f).connect(wet);
    configure=(p,now)=>{set(f.frequency,Math.min(c.sampleRate*.49,p.cutoff),c,now);set(f.Q,p.resonance,c,now)};
  }else if(d.type==='drive'){
    const pre=c.createGain(),shape=c.createWaveShaper(),post=c.createGain();
    shape.curve=curve;shape.oversample='2x';input.connect(pre).connect(shape).connect(post).connect(wet);
    configure=(p,now)=>{set(pre.gain,db(p.drive),c,now);set(post.gain,db(p.output),c,now)};
  }else if(d.type==='eq'){
    const bands=['lowshelf','peaking','highshelf'].map((type,i)=>{
      const f=c.createBiquadFilter();f.type=type;f.frequency.value=[180,1300,6000][i];return f;
    });
    input.connect(bands[0]).connect(bands[1]).connect(bands[2]).connect(wet);
    configure=(p,n)=>bands.forEach((f,i)=>set(f.gain,[p.low,p.mid,p.high][i],c,n));
  }else if(d.type==='compressor'){
    const f=c.createDynamicsCompressor();input.connect(f).connect(wet);
    configure=(p,n)=>{for(const k of ['threshold','ratio','attack','release'])set(f[k],p[k]*(k==='attack'||k==='release'? .001:1),c,n)};
  }else if(d.type==='reverb'){
    const f=c.createBiquadFilter();input.connect(room(c)).connect(f).connect(wet);
    configure=(p,n)=>set(f.frequency,p.tone,c,n);
  }else if(d.type==='crusher'||d.type==='limiter'){
    const sh=c.createWaveShaper();input.connect(sh).connect(wet);
    configure=p=>{
      const res=2**(p.bits-1),lim=db(p.threshold);
      sh.curve=Float32Array.from({length:32769},(_,i)=>{
        const x=i/16384-1;return d.type==='limiter'?clamp(x,-lim,lim):Math.round(x*res)/res;
      });
    };
  }else if(d.type==='width'){
    const split=c.createChannelSplitter(2),join=c.createChannelMerger(2);
    const matrix=[0,1,2,3].map(i=>{const g=c.createGain();split.connect(g,i%2);g.connect(join,0,i>>1);return g});
    input.channelCountMode='explicit';input.channelCount=2;input.connect(split);join.connect(wet);
    configure=(p,n)=>matrix.forEach((g,i)=>set(g.gain,(1+((i===0||i===3)?1:-1)*p.width/100)/2,c,n));
  }else if(['chorus','flanger','phaser','tremolo'].includes(d.type)){
    const osc=c.createOscillator(),amp=c.createGain();
    osc.connect(amp);osc.start();dispose=()=>{osc.stop();osc.disconnect();amp.disconnect()};
    if(d.type==='phaser'){
      let tail=input;
      for(let i=0;i<4;i++){
        const f=c.createBiquadFilter();f.type='allpass';f.frequency.value=1000+250*i;
        amp.connect(f.frequency);tail=tail.connect(f);
      }
      tail.connect(wet);
    }else if(d.type==='tremolo'){
      const f=c.createGain();f.gain.value=.5;amp.connect(f.gain);input.connect(f).connect(wet);
    }else{
      const f=c.createDelay(.1);f.delayTime.value=d.type==='chorus'? .018:.004;
      amp.connect(f.delayTime);input.connect(f).connect(wet);
    }
    configure=(p,n)=>{
      set(amp.gain,p.depth*(d.type==='phaser'?1:d.type==='tremolo'? .005:.001),c,n);
      set(osc.frequency,p.rate,c,n);
    };
  }else{
    const dl=c.createDelay(4),fb=c.createGain();
    input.connect(dl).connect(wet);dl.connect(fb).connect(dl);
    configure=(p,now)=>{set(dl.delayTime,p.time*seconds(bpm),c,now);set(fb.gain,p.feedback/100,c,now)};
  }
  function update(now=false){
    const mix=d.enabled?(d.params.mix!==undefined?d.params.mix/100:1):0;
    set(wet.gain,mix,c,now);set(dry.gain,1-mix,c,now);configure(d.params,now);
  }
  update(true);return {input,output,update,dispose};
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
  const bus=room(c);bus.connect(master);nodes.push(bus);
  for(const t of s.tracks){
    const input=c.createGain(),vol=c.createGain(),pan=c.createStereoPanner(),fx=new Map();
    const send=c.createGain();
    const phase=c.createGain();phase.gain.value=t.phase?-1:1;
    if(t.mono){input.channelCount=1;input.channelCountMode='explicit'}
    input.connect(phase);let last=phase;
    for(const d of t.devices){
      const e=effect(c,d,s.bpm);fx.set(d.id,e);last.connect(e.input);last=e.output;
    }
    last.connect(pan).connect(vol).connect(master);meter(vol,t.id);
    vol.connect(send).connect(bus);nodes.push(send,phase);tracks.set(t.id,{input,vol,pan,fx,send,phase});
    nodes.push(input,vol,pan,...Array.from(fx.values()).flatMap(e=>[e.input,e.output]));
  }
  function mix(now=false){
    const solo=s.tracks.some(t=>t.solo);
    set(master.gain,s.master,c,now);
    for(const t of s.tracks){
      const ch=tracks.get(t.id);if(!ch)continue;
      set(ch.vol.gain,t.mute||(solo&&!t.solo)?0:t.volume,c,now);
      set(ch.pan.pan,t.pan,c,now);set(ch.send.gain,t.send,c,now);set(ch.phase.gain,t.phase?-1:1,c,now);
    }
  }
  mix(true);
  // Schedule the intersection of a clip with an arbitrary arrangement span.
  function schedule(t,x,at,elapsed,duration,beat){
    if(duration<1e-8)return;
    const spb=seconds(s.bpm),src=c.createBufferSource(),gain=c.createGain();
    src.buffer=playbackBuffer(x,s.bpm);
    const scale=src.buffer.duration/x.length;
    src.playbackRate.value=scale/spb;
    const finish=at+duration*spb, within=Math.max(0,elapsed);
    const baseGain=x.gain;
    const points=[[0,x.fadeIn?0:1],[x.fadeIn,1],[x.duration-x.fadeOut,1],[x.duration,x.fadeOut?0:1]];
    const levelAt=p=>Math.max(0,Math.min(1,x.fadeIn?p/x.fadeIn:1,x.fadeOut?(x.duration-p)/x.fadeOut:1));
    gain.gain.setValueAtTime(baseGain*levelAt(within),at);
    for(const [time,value] of points)
      if(time>within&&time<within+duration)gain.gain.linearRampToValueAtTime(baseGain*value,at+(time-within)*spb);
    gain.gain.linearRampToValueAtTime(baseGain*levelAt(within+duration),finish);
    const envelope=c.createGain(),auto=t.automation;
    if(auto.length){
      function valueAt(pos){
        const right=auto.findIndex(p=>p.beat>=pos);
        if(right<0)return auto.at(-1).value;
        if(!right)return auto[0].value;
        const a=auto[right-1],b=auto[right];return a.value+(b.value-a.value)*(pos-a.beat)/(b.beat-a.beat||1);
      }
      envelope.gain.setValueAtTime(valueAt(beat),at);
      for(const p of auto)if(beat<p.beat&&p.beat<beat+duration)
        envelope.gain.linearRampToValueAtTime(p.value,at+(p.beat-beat)*spb);
      envelope.gain.linearRampToValueAtTime(valueAt(beat+duration),finish);
    }
    src.connect(gain).connect(envelope).connect(tracks.get(t.id).input);
    src.start(at,Math.min((x.offset+within)*scale,src.buffer.duration));src.stop(finish);
    src.tcEnd=finish;src.tcStart=at;src.tid=t.id;
    if(!offline&&tape&&tape.events.length<12000){
      src.event={track:t.id,clip:{...x},offset:within,start:at,end:finish};
      tape.events.push(src.event);
    }
    sources.add(src);src.onended=()=>{sources.delete(src);src.disconnect();gain.disconnect();envelope.disconnect()};
  }
  function span(t,start,end,at,launch=null){
    const spb=seconds(s.bpm);
    const items=launch?[launch.clip]:t.clips;
    for(const x of items){
      const base=launch?launch.origin:x.start;
      const first=Math.max(0,Math.floor((start-base)/x.duration));
      const last=Math.min(launch?Infinity:x.repeats,Math.ceil((end-base)/x.duration));
      for(let k=first;k<last;k++){
        const a=base+x.duration*k,p=Math.max(a,start),q=Math.min(a+x.duration,end);
        if(q-p>1e-7)schedule(t,x,at+(p-start)*spb,p-a,q-p,p);
      }
    }
  }
  function click(start,end,at){
    for(let i=Math.ceil(start-1e-8);i<end-1e-8;i++){
      const time=at+(i-start)*seconds(s.bpm),osc=c.createOscillator(),g=c.createGain();
      osc.frequency.value=i%4?880:1320;g.gain.setValueAtTime(.21,time);g.gain.exponentialRampToValueAtTime(.0001,time+.055);
      osc.connect(g).connect(master);osc.start(time);osc.stop(time+.06);
    }
  }
  function cut(id,time){
    for(const src of sources)if(src.tid===id&&src.tcEnd>time){src.stop(time);src.tcEnd=time;if(src.event)src.event.end=time}
  }
  function close(){
    for(const src of sources){src.stop();src.disconnect()}
    for(const {fx} of tracks.values())for(const e of fx.values())e.dispose();
    for(const n of nodes)n.disconnect();
    master.disconnect();meters.clear();
  }
  return {tracks,meters,mix,span,click,cut,close};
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
// Stereo-linked waveform similarity overlap-add. Match on the louder
// channel, then move all channels together to preserve the stereo image.
const warps=new WeakMap();
function playbackBuffer(x,bpm){
  const source=x.buffer,rate=source.sampleRate;
  const pitch=2**(x.pitch/12);
  const ratio=x.stretch?x.length*seconds(bpm)*pitch/source.duration:pitch;
  if(!x.reverse&&Math.abs(ratio-1)<.0005)return source;
  const cached=warps.get(source);
  if(cached&&cached.ratio===ratio&&cached.reverse===x.reverse)return cached.buffer;
  const count=Math.round(source.length*ratio);
  if(count<1||count*source.numberOfChannels*4>MAX_AUDIO)throw Error('Stretched audio exceeds memory budget');
  const buffer=new AudioBuffer({sampleRate:rate,numberOfChannels:source.numberOfChannels,length:count});
  const src=[],dst=[];
  for(let ch=0;ch<source.numberOfChannels;ch++){
    const a=source.getChannelData(ch);
    src.push(x.reverse?a.slice().reverse():a);dst.push(buffer.getChannelData(ch));
  }
  const hop=Math.min(Math.round(rate*.022),Math.floor(source.length/3),Math.floor(count/2));
  if(Math.abs(ratio-1)<.0005||hop<48){
    for(let ch=0;ch<src.length;ch++)dst[ch].set(src[ch].subarray(0,count));
  }else{
    const search=Math.round(rate*.012),stride=Math.max(2,Math.round(rate/6000));
    for(let out=0;out<count;out+=hop){
      const predicted=Math.min(source.length-2*hop,Math.round(out/ratio));
      let best=predicted,score=-Infinity;
      if(out&&out+hop<count){
        const lo=Math.max(0,predicted-search),hi=Math.min(source.length-2*hop,predicted+search);
        let chan=0,power=0;
        for(let c=0;c<src.length;c++){
          let e=0;for(let j=0;j<hop;j+=stride)e+=dst[c][out+j]**2;
          if(e>power){chan=c;power=e}
        }
        if(power>1e-8){
          const a=src[chan],b=dst[chan];
          function match(i){
            let dot=0,energy=1e-9;
            for(let j=0;j<hop;j+=stride){const v=a[i+j];dot+=v*b[out+j];energy+=v*v}
            const sim=dot/Math.sqrt(power*energy)-.04*Math.abs(i-predicted)/search;
            if(sim>score){best=i;score=sim}
          }
          for(let i=lo;i<=hi;i+=stride)match(i);
          const near=best;
          for(let i=Math.max(lo,near-stride);i<=Math.min(hi,near+stride);i++)match(i);
        }
      }
      for(let c=0;c<src.length;c++){
        const a=src[c],b=dst[c],n=Math.min(2*hop,count-out);
        for(let j=0;j<n;j++){
          const w=out&&j<hop?j/hop:1;
          b[out+j]=b[out+j]*(1-w)+a[best+j]*w;
        }
      }
    }
  }
  warps.set(source,{ratio,reverse:x.reverse,buffer});return buffer;
}
function analyse(b,file,bpm){
  const data=b.getChannelData(0),sr=b.sampleRate,step=Math.round(sr/100),limit=Math.min(data.length,30*sr);
  const energy=[],onsets=[];let prev=0;
  for(let i=0;i<limit;i+=step){
    let sum=0;for(let j=i;j<Math.min(i+step,limit);j+=2)sum+=data[j]*data[j];
    const v=Math.sqrt(sum/step);energy.push(Math.max(0,v-prev));prev=v;
  }
  for(let i=1;i<energy.length-1;i++)if(energy[i]>.03&&energy[i]>=energy[i-1]&&energy[i]>energy[i+1]&&i-(onsets.at(-1)??-10)>6)onsets.push(i);
  const hint=file.name.match(/(?:^|[^0-9])(\d{2,3}(?:\.\d+)?)\s*[-_ ]?bpm/i);
  let detected=hint&&+hint[1]>=40&&+hint[1]<=240?+hint[1]:0;
  if(!detected&&onsets.length>=3){
    let score=0;
    for(let candidate=70;candidate<=185;candidate++){
      const lag=6000/candidate;
      let v=0;
      for(const i of onsets)for(let k=1;k<=4;k++){
        const j=Math.round(i+k*lag);
        v+=Math.max(energy[j]||0,energy[j-1]||0,energy[j+1]||0)/k;
      }
      v*=1-.1*Math.abs(candidate-bpm)/100;
      if(v>score){score=v;detected=candidate}
    }
    const beats=b.duration*detected/60,n=Math.round(beats);
    if(n>=2&&n<=64&&Math.abs(beats-n)<.16)detected=+(n*60/b.duration).toFixed(2);
  }
  // Chroma from 48 Goertzel bins. Correlate with major/minor key profiles.
  const chroma=Array(12).fill(0),win=Math.min(limit,Math.floor(sr*.16));
  for(let k=36;k<84;k++){
    const coeff=2*Math.cos(2*Math.PI*440*2**((k-69)/12)/sr);
    for(let i=0;i<=limit-win;i+=Math.max(win,Math.floor(limit/12))){
      let q1=0,q2=0;
      for(let j=i;j<i+win;j++){const v=data[j]+coeff*q1-q2;q2=q1;q1=v}
      chroma[k%12]+=Math.sqrt(Math.max(0,q1*q1+q2*q2-coeff*q1*q2));
    }
  }
  let key='—',best=0;
  for(const minor of [false,true])for(let base=0;base<12;base++){
    const weights=minor?[6,2,3,5,2,3,2,5,4,2,3,2]:[6,2,3,2,5,3,2,5,2,4,2,3];
    const v=weights.reduce((sum,w,i)=>sum+w*chroma[(base+i)%12],0);
    if(v>best){key='C C♯ D E♭ E F F♯ G A♭ A B♭ B'.split(' ')[base]+(minor?'m':'');best=v}
  }
  return {bpm:detected||null,key,onsets:onsets.map(i=>i/100)};
}

// Schedule each clip once per repetition. Keep a full cycle scheduled
// ahead so UI frame rate cannot set the beat clock.
const overrides=new Map();
let queuedTo=0;
function bounds(){
  return state.loop&&state.range?state.range:[0,state.beats];
}
function mappedBeat(beat){
  const [a,b]=bounds();
  return !state.loop?clamp(beat,0,b):beat<b?Math.max(0,beat):a+(beat-a)%(b-a);
}
function enqueue(from,to,only){
  const [a,b]=bounds(),spb=seconds(state.bpm);
  let p=from;
  while(p<to-1e-7){
    const start=mappedBeat(p);
    const duration=Math.min(to-p,b-start);
    if(duration<1e-8){p+=1e-7;continue}
    const when=anchor+p*spb;
    for(const t of only?[only]:state.tracks){
      const override=overrides.get(t.id);
      live.span(t,start,start+duration,when,override?{clip:override.clip,origin:start+override.at-p}:null);
    }
    if(!only&&state.click)live.click(start,start+duration,when);
    p+=duration;
  }
}
function pump(){
  if(!live)return;
  const [a,b]=bounds(),now=(ctx.currentTime-anchor)/seconds(state.bpm);
  if(!state.loop&&now>=b){pause(true);return}
  if(queuedTo-now>1.5/seconds(state.bpm))return;
  const until=state.loop?Math.max(queuedTo,now)+Math.max(b-a,2/seconds(state.bpm)):b;
  if(until>queuedTo){enqueue(Math.max(queuedTo,now),until);queuedTo=until}
}
function silence(){clearInterval(timer);live?.close();live=null}
function restart(beat){
  if(tape&&live){tape=null;status('Capture ended by arrangement edit · use launch controls during capture')}
  silence();
  const [a,b]=bounds();
  cursor=clamp(beat,0,state.beats);
  if(!state.playing)return;
  if(cursor>=b||cursor<a)cursor=a;
  for(const t of state.tracks)if(t.launched){
    const old=overrides.get(t.id);overrides.set(t.id,{clip:t.clips.find(x=>x.id===old?.clip.id)??t.clips[0],at:cursor});
  }
  for(const t of state.tracks)for(const x of t.clips)playbackBuffer(x,state.bpm);
  live=graph(ctx,state);queuedTo=cursor;
  anchor=ctx.currentTime+.025-cursor*seconds(state.bpm);if(tape)tape.start=ctx.currentTime+.025;
  pump();timer=setInterval(pump,80);
}
function pause(reset=false){
  if(tape){finishCapture();return}
  playPending=false;
  cursor=reset?0:position();state.playing=false;silence();
  if(reset){
    overrides.clear();if(previewId)state.message='';
    for(const t of state.tracks)t.launched=false;stopPreview();emit();
  }
  emit('transport');
}
async function play(){
  if(state.playing||playPending){pause();return}
  if(state.busy)return;
  if(!state.tracks.length){status('Import an audio file to start');return}
  try{
    playPending=true;await clock().resume();
    if(!playPending)return;
    playPending=false;stopPreview();state.playing=true;
    restart(cursor);emit('transport');status('');
  }catch(e){pause(true);status('Playback failed · '+e.message)}
}
function trigger(pairs){
  const spb=seconds(state.bpm);
  const beat=live?Math.ceil((ctx.currentTime+.03-anchor)/spb):0;
  for(const [t,x] of pairs){
    t.launched=!!x;
    if(x)overrides.set(t.id,{clip:x,at:beat});else overrides.delete(t.id);
    if(live){
      live.cut(t.id,anchor+beat*spb);
      enqueue(beat,queuedTo,t);
    }
  }
  emit();if(!state.playing&&pairs.some(([,x])=>x)){cursor=0;play()}
}
function launch(id){
  touch(id,'launch');
  const t=get(id);if(t)trigger([[t,t.launched?null:t.clips.find(x=>x.id===state.clipId)??t.clips[0]]]);
}
function scene(i){trigger(state.tracks.map(t=>[t,t.clips[i]??null]))}
function returnAll(){trigger(state.tracks.filter(t=>t.launched).map(t=>[t,null]))}

// The transport stays on the main context. Audition can run on a dedicated
// output with no connection to the master or the offline export graph.
let cue=null, routing=false;
async function cueOutput(requested){
  if(routing)return;
  routing=true;
  stopPreview();
  let next;
  try{
    if(requested===''){
      const old=cue;cue=null;state.audio.cue='';
      if(old)await old.close();
      return status('Audition routed to MAIN');
    }
    if(!clock().setSinkId)throw Error('Browser does not support output selection');
    const devices=(await deviceList()).filter(d=>d.kind==='audiooutput');
    const main=devices.find(d=>d.deviceId===(state.audio.output||'default'));
    if(!main||!main.groupId)throw Error('Allow device access and choose an explicit main output first');
    const choices=devices.filter(d=>d.deviceId&&d.deviceId!=='default'&&d.deviceId!=='communications'&&
      d.groupId&&d.groupId!==main.groupId&&d.deviceId!==main.deviceId);
    if(!choices.length)throw Error('No separate audio output available');
    const current=choices.findIndex(d=>d.deviceId===state.audio.cue);
    const device=requested?choices.find(d=>d.deviceId===requested):choices[(current+1)%choices.length];
    if(!device)throw Error('Choose a different device from the main output');
    next=new $audio({latencyHint:'interactive'});
    await next.setSinkId(device.deviceId);
    if(next.sinkId!==device.deviceId)throw Error('Output change was not confirmed');
    const old=cue;
    cue=next;next=null;state.audio.cue=device.deviceId;
    if(old)await old.close();
    status('Audition · '+(device.label||'separate device')+' · Alt Shift I for MAIN');
  }catch(e){
    if(next)await next.close().catch(()=>{});
    status('Cue unchanged · '+e.message);
  }finally{routing=false}
}
function auditionContext(){
  if(routing)throw Error('Wait for audio routing');
  if(!state.audio.cue)return clock();
  if(!cue||cue.sinkId!==state.audio.cue||cue.state==='closed')throw Error('Cue disconnected · choose an output again');
  return cue;
}
navigator.mediaDevices?.addEventListener?.('devicechange',()=>{
  if(!cue)return;
  stopPreview();cue.close().catch(()=>{});cue=null;
  status('Devices changed · audition paused · Alt Shift P to select cue');
});

function stopPreview(){
  if(previewSource){previewSource.onended=null;previewSource.stop();previewSource.disconnect();previewSource=null}
  previewGain?.disconnect();previewGain=null;previewId=null;
}
async function preview(id,clipId){
  const old=previewId;stopPreview();
  const t=get(id);
  if(!t||id===old){status('');return}
  try{
    const c=auditionContext();previewId=id;await c.resume();if(previewId!==id)return;
    const a=c.createBufferSource(),gain=c.createGain();
    a.buffer=t.clips.find(x=>x.id===clipId)?.buffer??t.buffer;gain.gain.value=Math.min(.45,state.master*.5);
    a.connect(gain).connect(c.destination);previewSource=a;previewGain=gain;
    a.onended=()=>{if(a===previewSource){previewId=null;previewSource=null;gain.disconnect();previewGain=null;status('')}};
    a.start();status((state.audio.cue?'Cue · ':'Main · ')+t.name);
  }catch(e){status(e.message)}
}
function edit(fn){
  const pos=position();checkpoint();fn();recalc(state);
  if(!state.tracks.length)pause(true);
  try{restart(pos)}catch(e){pause(true);status(e.message)}
  emit();
}
function update(id,patch){
  const t=get(id);if(!t)return;
  if(Object.keys(patch).length===1)touch(id,Object.keys(patch)[0]);
  const structural=['start','repeats','mono'].some(k=>k in patch);
  function apply(){
    for(const k of ['mute','solo','phase','mono'])if(k in patch)t[k]=!!patch[k];
    for(const k of ['volume','pan','send'])if(k in patch)t[k]=clamp(patch[k],k==='pan'?-1:0,k==='volume'?1.5:1);
    if('start' in patch)t.clips[0].start=clamp(patch.start,0,4096);
    if('repeats' in patch)t.clips[0].repeats=Math.round(clamp(patch.repeats,1,64));
  }
  if(structural)return edit(apply);
  checkpoint(id+Object.keys(patch));apply();live?.mix();emit('value');
}
function selectClip(id){
  const {t}=findClip(id);
  if(t){state.selected=t.id;state.clipId=id;emit()}
}
function boundClip(x){
  x.start=clamp(x.start,0,16384);
  x.offset=clamp(x.offset,0,Math.max(0,x.length-.01));
  x.duration=clamp(x.duration,.01,x.length-x.offset);
  x.repeats=Math.round(clamp(x.repeats,1,64));
  x.fadeIn=clamp(x.fadeIn,0,x.duration);
  x.fadeOut=clamp(x.fadeOut,0,x.duration-x.fadeIn);
  x.gain=clamp(x.gain,0,8);x.pitch=clamp(x.pitch,-24,24);
  x.reverse=!!x.reverse;x.stretch=!!x.stretch;
  if(x.length>2401)throw Error('Invalid clip duration');
  return x;
}
function editClip(id,patch){
  const {clip:x}=findClip(id);if(!x)return;
  const y={...x};
  if(+patch.sourceBpm>=30&&+patch.sourceBpm<=300){
    const next=clamp(x.buffer.duration*patch.sourceBpm/60,.01,2400),factor=next/x.length;
    y.duration*=factor;y.offset*=factor;y.length=next;
    y.analysis={...x.analysis,bpm:+patch.sourceBpm};
  }
  for(const k of ['start','duration','repeats','offset','gain','pitch','fadeIn','fadeOut','stretch','reverse'])
    if(k in patch)y[k]=patch[k];
  boundClip(y);
  if(y.stretch&&y.length*seconds(state.bpm)*2**(y.pitch/12)*y.buffer.sampleRate*y.buffer.numberOfChannels*4>MAX_AUDIO)
    return status('Clip is too long to stretch at this tempo');
  edit(()=>Object.assign(x,y));
}
function dropClip(t,x){
  t.clips.splice(t.clips.indexOf(x),1);
  if(!t.clips.length){overrides.delete(t.id);state.tracks.splice(state.tracks.indexOf(t),1)}
  else if(t.instrument)t.instrument=null;
}
function moveClip(id,tid,start){
  const {t,clip}=findClip(id),to=get(tid);if(!t||!to)return;
  if(t===to)return editClip(id,{start});
  if(to.instrument)return status('Choose an audio track');
  if(to.clips.length>=1024)return status('Maximum 1,024 clips per track');
  edit(()=>{dropClip(t,clip);clip.start=clamp(start,0,16384);to.clips.push(clip);state.selected=tid;state.clipId=id});
}
function deleteClip(){
  const {t,clip}=findClip();if(t)edit(()=>dropClip(t,clip));
}
let clipboard;
function copy(){
  const {clip}=findClip();if(clip){clipboard={...clip};status('Copied '+clip.name)}
}
function cloneClip(t,x,start){
  if(t.clips.length>=1024||start>16384)return status('Clip or timeline limit reached');
  const y={...x,id:uid(),start};
  t.clips.push(y);state.clipId=y.id;state.selected=t.id;
}
function paste(){
  const t=get(state.selected);if(!t||!clipboard)return;
  if(t.instrument)return status('Choose an audio track');
  edit(()=>cloneClip(t,clipboard,position()));
}
function duplicateClip(){
  const {t,clip:x}=findClip();
  if(t)edit(()=>cloneClip(t,x,x.start+x.duration*x.repeats));
}
function slice(n=2,point=null){
  const {t,clip:x}=findClip();if(!x)return;
  const end=x.start+x.duration*x.repeats;
  if(point!==null&&(point<x.start+.01||point>end-.01))return status('Place the playhead inside the selected clip');
  n=Math.floor(clamp(n,2,64));
  const pieces=[];
  for(let i=0;i<x.repeats;i++){
    const a=x.start+i*x.duration,b=a+x.duration;
    const cuts=point===null?Array.from({length:n+1},(_,k)=>a+x.duration*k/n):
      point>a+.009&&point<b-.009?[a,point,b]:[a,b];
    for(let j=1;j<cuts.length;j++){
      const step=cuts[j]-cuts[j-1];
      if(step<.009)return status('Selection too short');
      pieces.push({...x,id:uid(),repeats:1,start:cuts[j-1],duration:step,offset:x.offset+cuts[j-1]-a,
        fadeIn:j===1?Math.min(step,x.fadeIn):0,fadeOut:j===cuts.length-1?Math.min(step,x.fadeOut):0});
    }
  }
  if(t.clips.length+pieces.length>1025||pieces.at(-1).start>16384)return status('Too many slices');
  edit(()=>{t.clips.splice(t.clips.indexOf(x),1,...pieces);state.clipId=pieces.at(-1).id});
}
function normalize(){
  const {clip:x}=findClip();if(!x)return;
  let peak=0;
  const a=x.offset/x.length,b=(x.offset+x.duration)/x.length;
  for(let c=0;c<x.buffer.numberOfChannels;c++){
    const v=x.buffer.getChannelData(c);
    for(let i=Math.floor((x.reverse?1-b:a)*v.length);i<Math.floor((x.reverse?1-a:b)*v.length);i++)
      peak=Math.max(peak,Math.abs(v[i]));
  }
  if(peak)editClip(x.id,{gain:.95/peak});
}
function reorderArray(items,id,direction){
  const i=items.findIndex(item=>item.id===id),j=i+Math.sign(direction);
  if(i>=0&&j>=0&&j<items.length)edit(()=>items.splice(j,0,...items.splice(i,1)));
}
function setAuto(id,points){
  const t=get(id);if(t)edit(()=>t.automation=sortPoints(points));
}
function sortPoints(points){return points.slice(0,4096).map(p=>({beat:clamp(p.beat,0,16384),value:clamp(p.value,0,1.5)})).sort((a,b)=>a.beat-b.beat)}
function duplicate(id){
  const t=get(id);if(!t)return;
  if(state.tracks.length>=48)return status('Maximum 48 tracks');
  const copy=copyTrack(t);copy.id=uid();copy.solo=false;copy.mute=false;
  copy.clips.forEach(x=>x.id=uid());copy.devices.forEach(d=>d.id=uid());
  edit(()=>{state.tracks.push(copy);state.selected=copy.id});
}
function setRange(start,end){
  if(start===null)return edit(()=>state.range=null);
  const a=clamp(start,0,state.beats),b=clamp(end,0,state.beats);
  if(b-a<.025)return status('Select a longer range');
  edit(()=>{state.range=[a,b];state.loop=true});
}

function setDevice(id,did,patch){
  const d=get(id)?.devices.find(x=>x.id===did);if(!d)return;
  if(Object.keys(patch).length===1)touch(id,Object.keys(patch)[0],did);
  checkpoint(id+did+Object.keys(patch));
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
function importFiles(files,startBeat=0,trackId=null){
  const list=Array.from(files);
  if(!list.length)return;
  if(list.length===1&&/\.trackcraft$/i.test(list[0].name))return openProject(list[0]);
  return task('Importing audio',async()=>{
    const lane=get(trackId);
    if(lane&&lane.clips.length+list.length>1024)throw Error('Maximum 1,024 clips per track');
    if(lane?.instrument)throw Error('Choose an audio track');
    if(!lane&&list.length+state.tracks.length>48)throw Error('Up to 48 tracks per session');
    const result=[];let usage=sourceBytes();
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
      const analysis=analyse(b,file,state.bpm);
      let len=beatsFor(file,b.duration,state.bpm);
      if(analysis.bpm&&b.duration<=32){
        const n=analysis.bpm*b.duration/60;
        if(Math.abs(n-Math.round(n))<.06&&n>=1&&Math.round(n)<=b.duration*5.1)len=Math.round(n);
      }
      const t=initTrack(track(b,file.name.replace(/\.[^.]+$/,''),state.tracks.length+result.length,
        len,{start:clamp(startBeat,0,4096)}));
      t.clips[0].analysis=analysis;
      if(b.duration>60)t.clips[0].stretch=false;
      result.push(t);
    }
    startBeat=clamp(startBeat,0,16384);
    if(lane&&result.slice(0,-1).reduce((beat,t)=>beat+t.clips[0].duration,startBeat)>16384)
      throw Error('Imported clips would exceed the timeline');
    edit(()=>{
      if(!state.tracks.length)state.name=result[0].name;
      if(lane){
        for(const t of result){const x=t.clips[0];x.start=startBeat;x.color=lane.color;lane.clips.push(x);startBeat+=x.duration}
        state.selected=lane.id;
      }else{state.tracks.push(...result);state.selected=result[0].id}
      state.clipId=result[0].clips[0].id;
    });
    status('Imported '+result.length+' · '+result[0].name);
  });
}
function confirmReplace(){
  return !recorder&&!midi&&!state.busy&&(!dirty||confirm('Replace this session? Unsaved changes will be lost.'));
}
function replace(s){
  resetControls();
  pause(true);clearTimeout(saving);past.length=future.length=0;clipboard=null;
  s.library=state.library;s.audio=state.audio;state=s;dirty=false;recalc(s);emit();
}
function download(blob,extension){
  const url=URL.createObjectURL(blob),a=document.createElement('a');
  a.href=url;a.download=(state.name.replace(/[^a-z0-9 _.-]/ig,'_').slice(0,80)||'Mix')+extension;
  document.body.append(a);a.click();a.remove();setTimeout(()=>URL.revokeObjectURL(url),30000);
}
// One bounded manifest and a de-duplicated bank of planar Float32LE sources.
// Keep the old primary source fields so single-clip projects remain readable.
function pack(){
  const sources=[],parts=[],ids=new Map();let total=0;
  function source(b){
    if(!ids.has(b)){
      total+=bytes(b);
      if(total>MAX_AUDIO||ids.size>=512)throw Error('Project exceeds the source bank size limit');
      ids.set(b,sources.length);
      sources.push({channels:b.numberOfChannels,rate:b.sampleRate,frames:b.length});
      for(let c=0;c<b.numberOfChannels;c++)parts.push(b.getChannelData(c));
    }
    return ids.get(b);
  }
  function storeArrangement(s){
    const {bpm,master,range,markers}=s;
    const tracks=s.tracks.map(t=>{
      const {name,color,start,length,repeats,volume,pan,mute,solo,send,phase,mono,automation}=t;
      if(t.clips.length>1024||t.clips.some(x=>x.start>16384||x.start<0||!Number.isFinite(x.start)))
        throw Error('Too many clips or a clip outside the timeline');
      const clips=t.clips.map(x=>{
        const {id,buffer,peaks,...meta}=x;
        return {...meta,source:source(buffer)};
      });
      const instrument=t.instrument?{...t.instrument,sample:t.instrument.sample?source(t.instrument.sample):undefined}:undefined;
      return {name,color,start,length,repeats,volume,pan,mute,solo,send,phase,mono,automation,clips,instrument,
        devices:t.devices.map(({type,params,enabled})=>({type,params,enabled})),source:clips[0].source};
    });
    const selectedIndex=s.tracks.findIndex(t=>t.id===s.selected);
    const clipIndex=s.tracks[selectedIndex]?.clips.findIndex(x=>x.id===s.clipId)??0;
    return {bpm,master,range,markers,tracks,selectedIndex,clipIndex};
  }
  const obj={...storeArrangement(state),name:state.name,loop:state.loop,version:state.version,versions:state.versions,
    alternates:state.alternates.map((a,i)=>a&&i!==state.version?storeArrangement(a):null),sources,revision:2};
  const manifest=new TextEncoder().encode(JSON.stringify(obj));
  if(manifest.length>8388608)throw Error('Project metadata too large');
  const len=new DataView(new ArrayBuffer(4));len.setUint32(0,manifest.length,true);
  return new Blob(['TRKCRF01',len,manifest,...parts],{type:'application/octet-stream'});
}
function valid(test){if(!test)throw Error('Invalid or unsupported TrackCraft project')}
function number(n,min,max){valid(Number.isFinite(n)&&n>=min&&n<=max);return n}
function int(n,min,max){valid(Number.isInteger(n));return number(n,min,max)}
function readName(name){valid(typeof name==='string'&&name.length<=100);return name}
async function unpack(file){
  valid(file.size>=12&&file.size<=MAX_AUDIO+8388620);
  const header=await file.slice(0,12).arrayBuffer();
  valid(new TextDecoder().decode(header.slice(0,8))==='TRKCRF01');
  const len=int(new DataView(header).getUint32(8,true),1,8388608);
  const obj=JSON.parse(await file.slice(12,12+len).text());
  valid(Array.isArray(obj.sources)&&obj.sources.length<=512);
  const buffers=[],peaks=[];let offset=12+len;
  for(const src of obj.sources){
    const sampleRate=number(src.rate,8000,192000),channels=int(src.channels,1,2);
    const frames=int(src.frames,1,sampleRate*MAX_SECONDS+1);
    valid(offset+frames*4*channels<=file.size);
    const buf=new AudioBuffer({sampleRate,length:frames,numberOfChannels:channels});
    for(let ch=0;ch<channels;ch++){
      const data=new Float32Array(await file.slice(offset,offset+frames*4).arrayBuffer());
      for(let i=0;i<data.length;i++)valid(Number.isFinite(data[i])&&Math.abs(data[i])<=128);
      buf.copyToChannel(data,ch);offset+=4*frames;
    }
    buffers.push(buf);peaks.push(waveform(buf));
  }
  valid(offset===file.size);
  const buf=i=>buffers[int(i,0,buffers.length-1)];
  function loadArrangement(a){
    const s=session(readName(obj.name),number(a.bpm,40,240));s.master=number(a.master,0,1.5);
    valid(Array.isArray(a.tracks)&&a.tracks.length<=48);
    s.tracks=a.tracks.map((t,i)=>{
      valid(Array.isArray(t.devices)&&t.devices.length<=12&&typeof t.color==='string'&&/^#[0-9a-f]{6}$/i.test(t.color));
      const raw=t.clips??[t];valid(Array.isArray(raw)&&raw.length&&raw.length<=1024);
      const clips=raw.map(c=>{
        const buffer=buf(c.source);const length=number(c.length,.01,2401);
        valid(length>=buffer.duration*.45&&length<=buffer.duration*5.1);
        const name=readName(c.name??t.name);
        const analysis=c.analysis?{bpm:clamp(c.analysis.bpm,0,300)||null,key:readName(c.analysis.key??'—'),
          onsets:(c.analysis.onsets??[]).slice(0,500).map(x=>clamp(x,0,MAX_SECONDS))}:null;
        return boundClip({id:uid(),buffer,peaks:peaks[c.source],length,name,color:t.color,analysis,
          start:number(c.start,0,16384),duration:number(c.duration??length,.009,2401),offset:c.offset??0,
          repeats:int(c.repeats,1,64),gain:c.gain??1,pitch:c.pitch??0,reverse:!!c.reverse,
          stretch:c.stretch??false,fadeIn:c.fadeIn??0,fadeOut:c.fadeOut??0});
      });
      const instrument=t.instrument?instrumentSpec({...t.instrument,sample:t.instrument.sample==null?null:buf(t.instrument.sample)}):undefined;
      const result={id:uid(),name:readName(t.name),color:t.color,clips,instrument,
        volume:number(t.volume,0,1.5),pan:number(t.pan,-1,1),mute:!!t.mute,solo:!!t.solo,launched:false,
        send:clamp(t.send??0,0,1),mono:!!t.mono,phase:!!t.phase,automation:sortPoints(t.automation??[]),
        devices:t.devices.map(d=>{valid(typeof d.type==='string'&&d.params&&typeof d.params==='object');return device(d.type,d.params,d.enabled)})};
      primary(result);return result;
    });
    init(s);s.loop=!!obj.loop;
    if(Number.isInteger(a.selectedIndex)&&s.tracks[a.selectedIndex]){
      const current=s.tracks[a.selectedIndex];s.selected=current.id;
      s.clipId=(current.clips[a.clipIndex]||current.clips[0]).id;
    }
    s.markers=(a.markers??[]).slice(0,2048).map(m=>({beat:number(m.beat,0,16384),name:readName(m.name)}));
    if(a.range) s.range=[number(a.range[0],0,s.beats),number(a.range[1],a.range[0]+.001,s.beats)];
    return s;
  }
  const s=loadArrangement(obj);
  if(obj.versions){
    valid(Array.isArray(obj.versions)&&obj.versions.length<=12);
    s.versions=obj.versions.map(readName);s.version=int(obj.version,0,s.versions.length-1);
    s.alternates=s.versions.map((_,i)=>i===s.version?null:arrangement(loadArrangement(obj.alternates[i])));
  }
  return s;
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
async function render(s,range=null){
  const [start,end]=range||[0,s.beats],spb=seconds(s.bpm),duration=(end-start)*spb,rate=48000;
  if(duration>MAX_SECONDS)throw Error('Browser export limit is 10 minutes · use native tools for longer sets');
  const c=new OfflineAudioContext(2,Math.round(duration*rate),rate);
  const g=graph(c,s,true);
  try{
    for(const t of s.tracks)g.span(t,start,end,0);
    return await c.startRendering();
  }finally{g.close()}
}
function wav(buffer,bits=16,normalize=false){
  if(![16,24,32].includes(bits))throw Error('Select 16, 24 or 32 bits');
  const width=bits/8;
  const data=new DataView(new ArrayBuffer(44+buffer.length*width*2));
  function tag(pos,text){for(let i=0;i<text.length;i++)data.setUint8(pos+i,text.charCodeAt(i))}
  tag(0,'RIFF');data.setUint32(4,data.byteLength-8,true);tag(8,'WAVEfmt ');
  data.setUint32(16,16,true);data.setUint16(20,bits===32?3:1,true);data.setUint16(22,2,true);
  data.setUint32(24,buffer.sampleRate,true);data.setUint32(28,buffer.sampleRate*width*2,true);
  data.setUint16(32,width*2,true);data.setUint16(34,bits,true);tag(36,'data');data.setUint32(40,data.byteLength-44,true);
  let peak=0;
  if(normalize)for(let ch=0;ch<2;ch++){
    const v=buffer.getChannelData(ch);
    for(let j=0;j<v.length;j++)peak=Math.max(peak,Math.abs(v[j]));
  }
  const gain=peak ? .98/peak : 1;
  for(let ch=0;ch<2;ch++){
    const samples=buffer.getChannelData(ch);
    for(let i=0;i<samples.length;i++){
      const p=44+width*(i*2+ch),v=samples[i]*gain;
      if(bits===32)data.setFloat32(p,v,true);
      else if(bits===16)data.setInt16(p,Math.round(clamp(v,-1,1)*32767),true);
      else{
        const n=Math.round(clamp(v,-1,1)*8388607);data.setUint16(p,n&65535,true);data.setUint8(p+2,n>>16);
      }
    }
  }
  return new Blob([data],{type:'audio/wav'});
}
// ZIP store mode for stems, single browser download.
async function stemZip(files){
  const central=[],data=[];let cursor=0;
  const table=Uint32Array.from({length:256},(_,i)=>{for(let j=0;j<8;j++)i=i&1?(i>>>1)^0xedb88320:i>>>1;return i});
  const u16=n=>[n&255,n>>8&255],u32=n=>[...u16(n),...u16(n>>>16)];
  for(const [name,blob] of files){
    const file=new TextEncoder().encode(name),audio=new Uint8Array(await blob.arrayBuffer());
    let crc=0xffffffff;
    for(let i=0;i<audio.length;i++)crc=table[(crc^audio[i])&255]^(crc>>>8);
    const common=[...u16(20),...u16(2048),...u16(0),...u16(0),...u16(33),...u32(~crc),...u32(blob.size),...u32(blob.size),...u16(file.length),0,0];
    const head=new Uint8Array([...u32(0x04034b50),...common,...file]);
    data.push(head,blob);
    central.push(new Uint8Array([...u32(0x02014b50),20,0,...common,...Array(10).fill(0),...u32(cursor),...file]));
    cursor+=head.length+blob.size;
  }
  const end=new Uint8Array([...u32(0x06054b50),0,0,0,0,...u16(files.length),...u16(files.length),...u32(central.reduce((n,b)=>n+b.length,0)),...u32(cursor),0,0]);
  return new Blob([...data,...central,end],{type:'application/zip'});
}
function exportWav({bits=16,normalize=false,stems=false,range=false}={}){
  if(!state.tracks.length){status('Add audio to export');return}
  return task('Rendering arrangement',async()=>{
    const s={...state,...arrangement(state)},selection=range?s.range:null;
    if(range&&!selection)throw Error('Set a range first');
    if(stems){
      const files=[];
      if((selection?selection[1]-selection[0]:s.beats)*seconds(s.bpm)*s.tracks.length*48000*bits/4>900000000)
        throw Error('Stem archive would exceed 900 MB · shorten the range');
      for(const [i,t] of s.tracks.entries()){
        state.busy='Stem '+(i+1)+' / '+s.tracks.length;emit('status');
        const b=await render({...s,tracks:[{...t,mute:false,solo:false}]},selection);
        files.push([String(i+1).padStart(2,'0')+'-'+t.name.replace(/[^a-z0-9 _-]/gi,'_')+'.wav',wav(b,+bits,normalize)]);
      }
      download(await stemZip(files),'-stems.zip');
    }else download(wav(await render(s,selection),+bits,normalize),'.wav');
    status('Exported '+bits+' bit · stereo · 48 kHz');
  });
}
// Small deterministic software instruments. Render a pattern once per edit
// so the live transport and offline exporter use identical samples.
const waves=['sine','triangle','sawtooth','square'];
function instrumentSpec(a){
  if(!['synth','bass','pad','drums','sampler'].includes(a.type))throw Error('Unknown instrument');
  const beats=clamp(a.beats,1,256);
  const notes=a.notes.slice(0,4096).map(n=>({beat:clamp(n.beat,0,beats),duration:clamp(n.duration,.015625,beats),
    velocity:clamp(n.velocity,0,1),note:Math.round(clamp(n.note,0,127))})).filter(n=>n.beat<beats);
  if(notes.reduce((n,x)=>n+x.duration,0)>1024)throw Error('Pattern too dense');
  return {type:a.type,beats,notes,wave:waves.includes(a.wave)?a.wave:'triangle',swing:clamp(a.swing||0,0,.6),sample:a.sample};
}
function synth(a,bpm){
  const sr=44100,spb=seconds(bpm),TAU=Math.PI*2;
  const b=new AudioBuffer({sampleRate:sr,length:Math.ceil(a.beats*spb*sr),numberOfChannels:1});
  const y=b.getChannelData(0);
  let seed=6543;
  for(const ev of a.notes){
    const beat=ev.beat+(Math.round(ev.beat*4)%2?a.swing*.25:0);
    const start=Math.round(sr*beat*spb),freq=440*2**((ev.note-69)/12);
    const type=a.type,sample=a.sample?.getChannelData(0),speed=sample?2**((ev.note-60)/12)*a.sample.sampleRate/sr:1;
    const attack=type==='pad'? .07:type==='drums'? .0008:.005;
    const n=Math.min(y.length-start,Math.round(sr*(type==='drums'?.32:ev.duration*spb)));
    const drum=ev.note===36?0:ev.note===38?1:ev.note===42?2:ev.note%4;
    let last=0;
    for(let i=0;i<n;i++){
      const t=i/sr,p=t*freq;
      let v;
      if(type==='drums'){
        seed=(Math.imul(seed,1664525)+1013904223)>>>0;
        const noise=seed/2147483648-1;
        if(drum===0)v=2.5*Math.sin(TAU*(49*t+2.4*(1-Math.exp(-40*t))))*Math.exp(-10*t);
        else if(drum===1)v=(noise+.65*Math.sin(TAU*179*t))*Math.exp(-16*t);
        else v=(noise-last)*.55*Math.exp(-(drum===2?55:15)*t);
        last=noise;
      }else if(type==='sampler')v=sample?.[Math.floor(i*speed)]??0;
      else{
        v=a.wave==='triangle'?1-4*Math.abs(p%1-.5):a.wave==='square'?(p%1<.5? .8:-.8):
          a.wave==='sawtooth'?2*(p%1)-1:Math.sin(TAU*p);
        if(type==='bass')v=.65*v+.55*Math.sin(TAU*p*.5);
        if(type==='pad')v=.55*v+.36*Math.sin(TAU*p*1.004)+.3*Math.sin(TAU*p*1.5);
      }
      y[start+i]+=v*.29*ev.velocity*Math.min(1,i/(sr*attack),(n-i)/(sr*.012));
    }
  }
  return b;
}
function makeInstrument(spec){
  if(state.tracks.length>=48)return status('Maximum 48 tracks');
  const a=instrumentSpec(spec),trackName=a.type[0].toUpperCase()+a.type.slice(1);
  const sound=synth(a,state.bpm);
  if(bytes(sound)+sourceBytes()>MAX_AUDIO)return status('Not enough space for another instrument');
  const t=initTrack(track(sound,trackName,state.tracks.length,a.beats,{instrument:a}));
  edit(()=>{state.tracks.push(t);state.selected=t.id});
}
function addInstrument(type){
  const sample=type==='sampler'?findClip().clip?.buffer:undefined;
  if(type==='sampler'&&!sample)return status('Select an audio clip to sample');
  makeInstrument({type,notes:[],swing:0,beats:8,wave:type==='bass'?'sawtooth':'triangle',sample});
}
function instrument(id,patch){
  const t=get(id);if(!t?.instrument)return;
  const a=instrumentSpec({...t.instrument,...patch});
  const buffer=synth(a,state.bpm),peaks=waveform(buffer);
  if(sourceBytes(t)+bytes(buffer)>MAX_AUDIO)return status('Shorten the pattern to fit the project');
  edit(()=>{
    t.instrument=a;
    for(const x of t.clips){
      if(x.buffer!==t.buffer)continue;
      if(x.duration===x.length)x.duration=a.beats;
      Object.assign(x,{buffer,peaks,length:a.beats});boundClip(x);
    }
  });
}
async function note(n,v=.7){
  const c=clock();await c.resume();
  const a=get(state.selected)?.instrument;
  const buf=synth({type:'synth',wave:'triangle',...a,beats:1,notes:[{note:clamp(n,0,127),beat:0,duration:.7,velocity:clamp(v,0,1)}]},state.bpm);
  const source=c.createBufferSource(),g=c.createGain();source.buffer=buf;g.gain.value=state.master;
  source.connect(g).connect(c.destination);source.start();
}
const libraryFiles=new Map();
function scanFolder(files){
  for(const f of Array.from(files)){
    if(!/\.(wav|aiff?|mp3|flac|m4a|ogg|aac|opus|webm)$/i.test(f.name))continue;
    const key=f.webkitRelativePath||f.name;
    if(libraryFiles.has(key))continue;
    if(state.library.length>=5000)break;
    libraryFiles.set(key,f);state.library.push({name:f.name,id:key,size:f.size,favorite:false});
  }
  emit();status(state.library.length+' audio files indexed');
}
function favorite(id){
  const item=state.library.find(a=>a.id===id);
  if(item){item.favorite=!item.favorite;state.library.sort((a,b)=>Number(b.favorite)-Number(a.favorite));emit()}
}
async function auditionSample(id){
  if(!libraryFiles.has(id))return;
  if(previewId===id){stopPreview();status('');return}
  try{
    stopPreview();previewId=id;
    const file=libraryFiles.get(id);
    if(file.size>MAX_AUDIO)throw Error('File too large');
    const c=auditionContext();await c.resume();
    const b=await c.decodeAudioData(await file.arrayBuffer());
    if(previewId!==id)return;
    const x=clipFrom(track(b,file.name,0,beatsFor(file,b.duration,state.bpm)));
    const src=c.createBufferSource(),g=c.createGain();src.buffer=playbackBuffer(x,state.bpm);
    g.gain.value=Math.min(.45,state.master*.5);src.connect(g).connect(c.destination);
    previewSource=src;previewGain=g;
    const when=state.playing?c.currentTime+(1-position()%1)*seconds(state.bpm):c.currentTime;
    src.onended=()=>{if(previewSource===src){stopPreview();status('')}};
    src.start(when);status((state.audio.cue?'Cue · ':'Main · ')+file.name);
  }catch(e){if(previewId===id)stopPreview();status(e.message)}
}
let recorder,midi,arming=false;
async function record(){
  if(recorder){if(recorder.state==='recording')recorder.stop();return}
  if(arming||state.busy)return;
  let stream;arming=true;
  try{
    const audio={echoCancellation:false,noiseSuppression:false,autoGainControl:false};
    if(state.audio.input)audio.deviceId={exact:state.audio.input};
    stream=await navigator.mediaDevices.getUserMedia({audio});
    const chunks=[],start=position(),bpm=state.bpm,session=state;
    const r=new MediaRecorder(stream);recorder=r;
    r.ondataavailable=e=>{if(e.data.size)chunks.push(e.data)};
    r.onerror=e=>status('Recording error · '+(e.error?.message||'Input unavailable'));
    r.onstop=async()=>{
      stream.getTracks().forEach(t=>t.stop());recorder=null;state.recording=false;emit();
      const recording=new Blob(chunks,{type:r.mimeType});
      try{
        if(state!==session||!recording.size||state.tracks.length>=48)throw Error('Keep recording separately');
        const b=await clock().decodeAudioData(await recording.arrayBuffer());
        if(b.duration>MAX_SECONDS||b.duration<.025||state!==session||bytes(b)+sourceBytes()>MAX_AUDIO)throw Error('Keep recording separately');
        const t=track(b,'Take '+(state.tracks.length+1),state.tracks.length,b.duration/seconds(bpm),{start});
        edit(()=>{state.tracks.push(t);state.selected=t.id});status('New recording added');
      }catch(e){download(recording,r.mimeType.includes('ogg')?'.ogg':'.webm');status('Recording downloaded separately')}
    };
    r.start(1000);state.recording=true;emit();status('Recording input · tap Record to finish');
  }catch(e){stream?.getTracks().forEach(t=>t.stop());recorder=null;status('Recording failed · '+e.message)}
  finally{arming=false}
}
async function deviceList(){
  try{return Array.from(await navigator.mediaDevices.enumerateDevices()).filter(d=>d.kind.startsWith('audio'))}
  catch(e){status(e.message);return []}
}
async function setAudio({input,output}){
  try{
    if(output!==undefined&&output!==state.audio.output){
      if(routing||state.audio.cue)throw Error('Reset cue with Alt Shift I before changing main output');
      await clock().setSinkId(output==='default'?'':output);
      state.audio.output=output;
    }
    if(input!==undefined)state.audio.input=input;
    emit();status('Audio routing updated');
  }catch(e){status('Output unavailable · '+e.message)}
}
// Session-only controller assignments. Bind to stable track/device IDs so
// moving a track cannot redirect a physical fader to a different channel.
const mappings=new Map(),ports=new Set();
let learn=null,touched=null,receiving=false;
function touch(id,key,did=null){
  if(!receiving)touched={id,key,did};
}
function control({id,key,did}){
  if(!id)return {value:state.master,max:1.5,apply:v=>TC.setMaster(v)};
  const t=get(id);
  if(!t)return;
  if(key==='launch')return {trigger:()=>launch(id)};
  if(did){
    const d=t.devices.find(x=>x.id===did);
    if(!d)return;
    if(key==='enabled')return {trigger:()=>setDevice(id,did,{enabled:!d.enabled})};
    const p=params[d.type][key];
    if(p)return {...p,value:d.params[key],apply:v=>setDevice(id,did,{[key]:v})};
  }else if(['mute','solo','phase','mono'].includes(key)){
    return {trigger:()=>update(id,{[key]:!t[key]})};
  }else if(['volume','send','pan'].includes(key)){
    return {value:t[key],min:key==='pan'?-1:0,max:key==='volume'?1.5:1,apply:v=>update(id,{[key]:v})};
  }
}
function controlInput({currentTarget,data:[op,n,v]}){
  const cc=(op&240)===176,down=(op&240)===144&&v>0;
  if(state.busy||(!cc&&!down)||!Number.isFinite(v))return;
  const name=JSON.stringify([currentTarget.id,op,n]);
  if(learn){
    const c=control(learn);
    if(!c){learn=null;return}
    if(!cc&&!c.trigger)return status('Move a controller fader or knob');
    mappings.set(name,{target:learn,last:v,active:false});
    status('Mapped '+learn.key+' · '+(cc?'CC ':'Note ')+n);
    learn=null;return;
  }
  const binding=mappings.get(name);
  if(!binding)return;
  const c=control(binding.target);
  if(!c){mappings.delete(name);return}
  const last=binding.last;binding.last=v;
  receiving=true;
  try{
    if(c.trigger){
      if(down||(last<64&&v>=64))c.trigger();
      return;
    }
    // Pick up from the current value before applying an absolute CC.
    const lo=c.min??0,span=c.max-lo,desired=(c.value-lo)*127/span;
    if(binding.active&&Math.abs(last-desired)>Math.max(2,(c.step||0)*127/span))binding.active=false;
    if(!binding.active&&(desired-last)*(desired-v)>0&&Math.abs(v-desired)>1)return;
    binding.active=true;
    const next=v*span/127;
    c.apply(lo+(c.step?Math.round(next/c.step)*c.step:next));
  }finally{receiving=false}
}
function resetControls(){
  for(const p of ports)p.removeEventListener('midimessage',controlInput);
  ports.clear();mappings.clear();learn=touched=null;
}
async function learnControl(){
  if(learn){learn=null;return status('MIDI learn cancelled')}
  if(!touched||!control(touched))return status('Adjust a mixer or device control first');
  const target=learn=touched;
  try{
    const access=await navigator.requestMIDIAccess();
    if(learn!==target)return;
    if(!access.inputs.size)throw Error('No MIDI inputs found');
    for(const port of access.inputs.values()){
      ports.add(port);port.addEventListener('midimessage',controlInput);
    }
    status('Learning '+target.key+' · move a control or press Alt Shift M to cancel');
  }catch(e){if(learn===target){learn=null;status('MIDI learn unavailable · '+e.message)}}
}

function keyEvent(n,v){
  if(v>0)note(n,v);
  if(!midi)return;
  const beat=(performance.now()-midi.time)/1000/seconds(midi.bpm);
  if(v>0)midi.active.set(n,{note:n,velocity:v,beat});
  else if(midi.active.has(n)){
    const ev=midi.active.get(n);midi.notes.push({...ev,duration:Math.max(.04,beat-ev.beat)});midi.active.delete(n);
  }
}
async function recordMidi(){
  if(midi){
    for(const k of midi.active.keys())keyEvent(k,0);
    const notes=midi.notes;for(const port of midi.ports)port.onmidimessage=null;
    midi=null;state.midiRecording=false;
    if(notes.length){
      const end=Math.min(256,Math.ceil(Math.max(...notes.map(n=>n.beat+n.duration))/4)*4);
      makeInstrument({type:'synth',notes,beats:end,wave:'triangle'});
    }
    emit();status(notes.length+' MIDI notes captured');return;
  }
  await clock().resume();
  midi={active:new Map(),time:performance.now(),bpm:state.bpm,notes:[],ports:[]};const take=midi;
  state.midiRecording=true;emit();status('Recording MIDI · play A W S E D F T G Y H U J K');
  try{
    const access=await navigator.requestMIDIAccess();
    if(take!==midi)return;
    for(const port of access.inputs.values()){
      midi.ports.push(port);port.onmidimessage=({data:[op,n,v]})=>{
        if((op&240)===144)keyEvent(n,v/127);else if((op&240)===128)keyEvent(n,0);
      };
    }
  }catch{if(midi)status('Recording computer keyboard only · A W S E D F T G Y H U J K')}
}
function exportMidi(){
  const tracks=state.tracks.filter(t=>t.instrument);
  if(!tracks.length)return status('Add an instrument pattern first');
  const out=[],byte=n=>out.push(n&255),word=n=>{byte(n>>8);byte(n)},long=n=>{word(n>>16);word(n)};
  function tag(s){for(const c of s)byte(c.charCodeAt(0))}
  function delta(n){let d=[n&127];while(n>>=7)d.unshift((n&127)|128);out.push(...d)}
  tag('MThd');long(6);word(1);word(tracks.length);word(480);
  for(const [index,t] of tracks.entries()){
    tag('MTrk');const pos=out.length;long(0);
    const tempo=Math.round(60000000/state.bpm);
    out.push(0,255,81,3);byte(tempo>>16);word(tempo);
    const events=[],chan=t.instrument.type==='drums'?9:index%9;
    for(const x of t.clips)for(let i=0;i<x.repeats;i++)for(const n of t.instrument.notes){
      const a=n.beat-x.offset;if(a<0||a>=x.duration)continue;
      const start=x.start+x.duration*i+a;
      events.push([Math.round(start*480),144+chan,n.note,Math.round(n.velocity*127)],
        [Math.round((start+Math.min(n.duration,x.duration-a))*480),128+chan,n.note,0]);
      if(events.length>300000)return status('Too many MIDI events');
    }
    let tick=0;
    for(const [time,op,n,v] of events.sort((a,b)=>a[0]-b[0]||a[1]-b[1])){delta(time-tick);tick=time;out.push(op,n,v)}
    out.push(0,255,47,0);const len=out.length-pos-4;for(let j=0;j<4;j++)out[pos+j]=(len>>(24-j*8))&255;
  }
  download(new Blob([new Uint8Array(out)],{type:'audio/midi'}),'.mid');
}
function importMidi(file){
  if(!file)return;
  return task('Reading MIDI',async()=>{
    if(file.size>8388608)throw Error('MIDI file too large');
    const d=new DataView(await file.arrayBuffer());let pos=0;
    const b=()=>d.getUint8(pos++),word=()=>256*b()+b(),long=()=>word()*65536+word();
    function delta(){let v=0;for(let i=0;i<4;i++){const a=b();v=v*128+(a&127);if(a<128)return v}throw Error('Invalid MIDI time')}
    if(long()!==0x4d546864||long()!==6||word()>1)throw Error('Expected format 0 or 1 MIDI');
    const count=word(),ppq=word();if(!ppq||ppq>32767)throw Error('Unsupported MIDI timebase');
    const parts=[];
    for(let i=0;i<count;i++){
      if(long()!==0x4d54726b)throw Error('Invalid MIDI track');
      const len=long(),end=pos+len,notes=[],open=new Map();let tick=0,op=0,drums=false;
      if(end>d.byteLength)throw Error('Incomplete MIDI track');
      while(pos<end){
        tick+=delta();const a=b();
        if(a>=128)op=a;else pos--;
        if(op===255||op===240||op===247){if(op===255)b();const size=delta();pos+=size;op=0;continue}
        if(op<128||op>239)throw Error('Unsupported MIDI event');
        const n=b(),kind=op>>4;if(kind===12||kind===13)continue;
        const v=b(),id=(op&15)*128+n;
        if(kind===9&&v){open.set(id,{note:n,velocity:v/127,beat:tick/ppq});if((op&15)===9)drums=true}
        else if((kind===8||kind===9)&&open.has(id)){
          const e=open.get(id);notes.push({...e,duration:tick/ppq-e.beat});open.delete(id);
        }
      }
      if(pos!==end)throw Error('Invalid MIDI length');
      if(notes.length){
        if(tick/ppq>256||notes.length>4096)throw Error('Import MIDI patterns up to 256 beats and 4096 notes');
        parts.push({type:drums?'drums':'synth',notes,beats:Math.max(4,Math.ceil(tick/ppq/4)*4)});
      }
    }
    if(!parts.length)throw Error('No notes in file');
    if(state.tracks.length+parts.length>48)throw Error('Too many tracks');
    for(const a of parts)makeInstrument(a);
  });
}
// Read only an explicitly chosen clock file. Never send tempo or transport.
let clockRead=null;
function syncStamp(event,now=Date.now()){
  const {at,bpm,phase,source,quantum}=event;
  if(![at,bpm,phase].every(Number.isFinite)||bpm<40||bpm>240||![1,4].includes(quantum)||
    !['DeckCraft','Link'].includes(source)||Math.abs(now-at)>1000)throw Error('No fresh clock signal');
  const beats=phase+(now-at)/1000/seconds(bpm);
  return {source,bpm,phase:(beats%quantum+quantum)%quantum,quantum};
}
async function followClock(){
  if(clockRead){clockRead=null;status('External clock off');return}
  try{
    if(!window.showOpenFilePicker)throw Error('Clock files require Chromium');
    const [handle]=await window.showOpenFilePicker({types:[{description:'TrackCraft clock',accept:{'application/json':['.json']}}]});
    const token={};clockRead=token;
    let lastChange=0,lastOK=Date.now(),first=true;
    while(clockRead===token){
      try{
        const f=await handle.getFile();if(f.size>1024)throw Error('Choose a clock file');
        const event=JSON.parse(await f.text()),stamp=syncStamp(event);
        if(clockRead!==token)return;
        lastOK=Date.now();
        if(first||Math.abs(stamp.bpm-state.bpm)>.2&&lastOK-lastChange>1000){
          if(Math.abs(stamp.bpm-state.bpm)>.02)setTempo(+stamp.bpm.toFixed(2));
          lastChange=lastOK;
        }
        if(state.playing){
          const phase=syncStamp(event).phase,q=stamp.quantum;
          const diff=((phase-position())%q+1.5*q)%q-q*.5;
          if(Math.abs(diff)>.12&&lastOK-lastChange>1300){
            restart(Math.max(0,position()+diff+.025/seconds(state.bpm)));lastChange=lastOK;
          }
        }
        if(first)status('Following '+stamp.source+' · Alt Shift L to disconnect');
        first=false;
      }catch(e){
        if(Date.now()-lastOK>2200)throw Error('Clock lost · continuing on internal tempo');
      }
      await new Promise(resolve=>setTimeout(resolve,180));
    }
  }catch(e){clockRead=null;if(e.name!=='AbortError')status(e.message)}
}
window.addEventListener('keydown',e=>{
  if((e.ctrlKey||e.altKey)&&e.shiftKey&&e.code==='KeyL'&&!e.repeat){e.preventDefault();followClock()}
});
// Capture what the real-time scheduler plays, including loop boundaries
// and launch cuts. Source audio stays shared with the original project.
let tape=null;
function capturePerformance(){
  if(tape){finishCapture();return}
  if(!state.tracks.length||state.busy||state.recording||state.midiRecording)return;
  if(state.versions.length>=12)return status('Make room for another arrangement first');
  pause(true);
  tape={events:[],bpm:state.bpm};
  play().then(()=>{
    if(!state.playing)tape=null;
    else status('Capturing clip launches · Alt Shift R to finish');
  });
}
function finishCapture(){
  const take=tape;if(!take)return;tape=null;
  const now=ctx?.currentTime||0;
  pause(true);
  const start=take.events.reduce((a,event)=>Math.min(a,event.start),take.start??now);
  const byTrack=new Map();
  for(const e of take.events){
    const length=(Math.min(now,e.end)-e.start)/seconds(take.bpm);
    if(length<.01)continue;
    if(!byTrack.has(e.track))byTrack.set(e.track,[]);
    const items=byTrack.get(e.track);
    if(items.length>=1024||(e.start-start)/seconds(take.bpm)>16384){status('Capture too long · original unchanged');return}
    items.push({...e.clip,id:uid(),start:(e.start-start)/seconds(take.bpm),
      offset:e.clip.offset+e.offset,duration:Math.min(length,e.clip.duration-e.offset),repeats:1,
      fadeIn:Math.max(0,Math.min(e.clip.fadeIn-e.offset,length)),fadeOut:Math.max(0,Math.min(e.clip.fadeOut,length))});
  }
  if(!byTrack.size)return status('Capture empty · original unchanged');
  edit(()=>{
    state.versions.push('Live take '+state.versions.length);updateVersion(state.versions.length-1);
    state.tracks=state.tracks.filter(t=>byTrack.has(t.id));state.range=null;state.markers=[];
    for(const t of state.tracks){
      t.clips=byTrack.get(t.id).sort((a,b)=>a.start-b.start);
      t.instrument=null;t.launched=false;
    }
  });
  status('Captured into a new arrangement · original retained');
}
function bounce(){
  const t=get(state.selected);
  if(!t||state.tracks.length>=48)return;
  return task('Bouncing selected track',async()=>{
    const dry={...state,tracks:[{...copyTrack(t),mute:false,solo:false}],master:1};
    const b=await render(dry);
    if(sourceBytes()+bytes(b)>MAX_AUDIO)throw Error('Not enough project space for bounce');
    const flat=track(b,(t.name+' print').slice(0,90),state.tracks.length,state.beats,{volume:1});
    edit(()=>{
      flat.solo=t.solo;t.solo=false;t.mute=true;state.tracks.push(flat);state.selected=flat.id;
    });
    status('Bounced to a new track · original muted');
  });
}
function autoSlice(){
  const {clip:x,t}=findClip();if(!x)return;
  const secondsList=(x.analysis??analyse(x.buffer,{name:x.name},state.bpm)).onsets;
  const cuts=[x.offset,...secondsList.map(s=>s*x.length/x.buffer.duration)
    .filter(b=>b>x.offset+.05&&b<x.offset+x.duration-.05),x.offset+x.duration];
  if(cuts.length===2)return status('No clear attacks found');
  if(t.clips.length+x.repeats*(cuts.length-1)>1024)return status('Too many slices · trim the clip first');
  const list=[];
  for(let r=0;r<x.repeats;r++)for(let i=0;i<cuts.length-1;i++){
    const a=cuts[i],duration=cuts[i+1]-a;
    list.push({...x,id:uid(),offset:a,start:x.start+r*x.duration+a-x.offset,duration,repeats:1,fadeIn:0,fadeOut:0});
  }
  if(list.at(-1).start>16384)return status('Slices exceed the timeline');
  edit(()=>{t.clips.splice(t.clips.indexOf(x),1,...list);state.clipId=list[0].id});
}
function autoCrossfade(){
  const {t,clip:x}=findClip();if(!x)return;
  const other=t.clips.find(y=>y!==x&&y.repeats===1&&x.start>y.start&&x.start<y.start+y.duration);
  if(x.repeats!==1||!other)return status('Overlap two single clips, then select the later clip');
  const span=Math.min(x.duration,other.start+other.duration-x.start);
  edit(()=>{other.fadeOut=span;x.fadeIn=span;boundClip(other);boundClip(x)});
}
function processNotes(mode){
  const t=get(state.selected);if(!t?.instrument)return;
  const notes=t.instrument.notes.map(ev=>{
    if(mode==='quantize')return {...ev,beat:Math.round(ev.beat*4)/4};
    return {...ev,velocity:clamp(ev.velocity+(Math.random()-.5)*.12,.05,1),beat:Math.max(0,ev.beat+(Math.random()-.5)*.035)};
  });
  instrument(t.id,{notes});
}
function sourceBytes(replacing=null){
  const buffers=new Set();
  for(const mix of [state,...state.alternates.filter(Boolean)]){
    for(const t of mix.tracks){
      for(const x of t.clips)if(t!==replacing||x.buffer!==t.buffer)buffers.add(x.buffer);
      if(t.instrument?.sample)buffers.add(t.instrument.sample);
    }
  }
  return [...buffers].reduce((n,b)=>n+bytes(b),0);
}

function setTempo(n){
  if(!Number.isFinite(+n)||+n<=0)return;
  const next=clamp(n,40,240);
  if(state.tracks.some(t=>t.clips.some(x=>x.stretch&&x.length*seconds(next)*2**(x.pitch/12)*x.buffer.sampleRate*x.buffer.numberOfChannels*4>MAX_AUDIO)))
    return status('Clip too long for this tempo');
  edit(()=>state.bpm=next);
}
function mark(name){
  if(state.markers.length>=2048||position()>16384)return status('Marker limit reached');
  const beat=position();edit(()=>{state.markers.push({beat,name:String(name||'Section').slice(0,90)});state.markers.sort((a,b)=>a.beat-b.beat)});
}
const TC=window.TC={
  get state(){return state},get previewId(){return previewId},params,position,level,play,
  stop(){if(recorder)record();if(midi)recordMidi();pause(true)},
  subscribe(fn){listeners.add(fn);return ()=>listeners.delete(fn)},
  seek(beat){restart(beat);emit('transport')},
  setBpm:setTempo,setLoop(on){const p=position();checkpoint();state.loop=!!on;restart(p);emit('transport')},
  setMaster(n){touch(null,'master');checkpoint('master');state.master=clamp(n,0,1.5);if(previewGain)set(previewGain.gain,Math.min(.45,state.master*.5),previewGain.context,false);live?.mix();emit('value')},
  select(id){if(get(id))selectClip(get(id).clips[0].id)},
  update,addDevice,removeDevice,setDevice,remove,duplicate,launch,preview,importFiles,save,open:openProject,exportWav,
  newProject(){if(confirmReplace())replace(init(session()))},
  demo(){if(confirmReplace())replace(init(nightFerry()))},
  capturePerformance,autoCrossfade,bounce,processNotes,autoSlice,undo:()=>history(past,future),redo:()=>history(future,past),recover,
  selectClip,editClip,moveClip,split:()=>slice(2,position()),copy,paste,duplicateClip,deleteClip,normalize,slice,
  rename(id,name){if(get(id)&&name)edit(()=>get(id).name=String(name).slice(0,90))},
  reorder:(id,direction)=>reorderArray(state.tracks,id,direction),
  moveDevice:(id,did,direction)=>reorderArray(get(id).devices,did,direction),
  setClick(on){const p=position();state.click=!!on;restart(p);emit()},
  setRange,mark,jumpMarker(i){if(state.markers[i])TC.seek(state.markers[i].beat)},
  removeMarker(i){if(state.markers[i])edit(()=>state.markers.splice(i,1))},
  addVersion,switchVersion,scene,returnAll,setAuto,record,recordMidi,
  addInstrument,instrument,note,importMidi,exportMidi,scanFolder,favorite,auditionSample,
  addSample(id){const file=libraryFiles.get(id);if(file)return importFiles([file],Math.round(position()))},
  commands(){
    const actions=[
      [tape?'Finish launch capture':'Capture clip launches',capturePerformance],
      [clockRead?'Disconnect DJ clock':'Follow DJ clock…',followClock],
      [learn?'Cancel MIDI learn':'Learn last MIDI control',learnControl],
      ['Select next cue output',()=>cueOutput()],
    ];
    if(state.audio.cue)actions.push(['Route auditions to main',()=>cueOutput('')]);
    if(state.selected)actions.push(['Bounce selected track',bounce],['Crossfade overlap',autoCrossfade],['Slice at transients',autoSlice]);
    if(get(state.selected)?.instrument)actions.push(['Quantize pattern',()=>processNotes('quantize')],['Humanize pattern',()=>processNotes('humanize')]);
    if(mappings.size)actions.push(['Clear MIDI assignments',resetControls]);
    if(recovery)actions.push(['Recover previous autosave',()=>recover(true)]);
    return actions.map(([label,run])=>({label,run}));
  },
  deviceList,setAudio,cueOutput,learnControl,resetControls
};
const keys='awsedftgyhujk';
window.addEventListener('keyup',e=>{
  const i=keys.indexOf(e.key.toLowerCase());
  if(i>=0&&midi)keyEvent(60+i,0);
});
window.addEventListener('keydown',e=>{
  if(e.defaultPrevented||(e.altKey&&!e.shiftKey)||e.repeat||e.target.isContentEditable||e.target.matches('input:not([type=range]),select,textarea')||document.querySelector('dialog[open]'))return;
  const k=e.key.toLowerCase();
  if(e.ctrlKey||e.metaKey||e.altKey){
    const more={p:()=>cueOutput(),i:()=>cueOutput(''),o:()=>recover(true),m:learnControl,u:()=>{resetControls();status('MIDI assignments cleared')},r:capturePerformance,b:bounce,x:autoCrossfade,h:()=>processNotes('humanize'),q:()=>processNotes('quantize'),k:autoSlice};
    if(e.shiftKey&&Object.hasOwn(more,k)){e.preventDefault();more[k]();return}
    if(e.altKey)return;
    const action={z:e.shiftKey?TC.redo:TC.undo,y:TC.redo,c:copy,v:paste,d:duplicateClip,s:save,e:TC.split}[k];
    if(action){e.preventDefault();action()}return;
  }
  if(e.code==='Space'){e.preventDefault();play()}
  if(e.code==='Home'){e.preventDefault();TC.seek(0)}
  if(e.code==='Delete'){e.preventDefault();deleteClip()}
  if(keys.includes(k)&&(midi||get(state.selected)?.instrument)){e.preventDefault();keyEvent(60+keys.indexOf(k),.8)}
});
window.addEventListener('beforeunload',e=>{if(dirty||recorder||midi){e.preventDefault();e.returnValue=''}});
})();
