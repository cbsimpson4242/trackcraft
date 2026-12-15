/* TrackCraft UI — presentation layer. All behaviour goes through window.TC (engine.js). */
(function(){
'use strict';
const $=s=>document.querySelector(s),$$=s=>Array.from(document.querySelectorAll(s));
const f1=n=>(+n).toFixed(1);
const esc=s=>String(s==null?'':s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const clamp=(v,a,b)=>Math.max(a,Math.min(b,v));
const IC={play:'FM5 3.5v9l7-4.5z',pause:'FM4.5 3.5h2.6v9H4.5zM8.9 3.5h2.6v9H8.9z',stop:'FM4 4h8v8H4z',start:'FM3.5 4h1.6v8H3.5zM12.5 4v8L6.5 8z',loop:'M3 7.5V6a2 2 0 0 1 2-2h7M10 2l2 2-2 2M13 8.5V10a2 2 0 0 1-2 2H4M6 14l-2-2 2-2',arr:'M2 4h6M5 8h9M2 12h5M10 12h4',mix:'M4 2v12M8 2v12M12 2v12M2.5 10h3M6.5 5h3M10.5 8h3',grid:'M2.5 2.5h4v4h-4zM9.5 2.5h4v4h-4zM2.5 9.5h4v4h-4zM9.5 9.5h4v4h-4z',side:'M2 3h12v10H2zM10 3v10',wave:'M1.5 8h1.5l1-3 1.5 7 1.5-9 1.5 8 1.5-5 1 3h3',plus:'M8 3.5v9M3.5 8h9',pow:'M8 2.5v5M4.8 4.6a5 5 0 1 0 6.4 0',srch:'M7 3a4 4 0 1 0 .01 0zM10 10l3.5 3.5',fold:'M2 4.5h4l1.5 1.5H14v6.5H2z',star:'M8 2.5l1.7 3.5 3.8.5-2.8 2.6.7 3.8L8 11.1l-3.4 1.8.7-3.8L2.5 6.5l3.8-.5z',spk:'M2.5 6H5l3.5-3v10L5 10H2.5zM11 5.5a3.5 3.5 0 0 1 0 5',x:'M4.5 4.5l7 7M11.5 4.5l-7 7',save:'M3 2.5h8l2.5 2.5v8.5h-11zM5.5 2.5v3h4.5v-3M5 13.5v-4h6v4',dl:'M8 2.5v8M4.5 7.5 8 11l3.5-3.5M3 13.5h10',imp:'M8 10.5v-8M4.5 6 8 2.5 11.5 6M3 13.5h10',new:'M4 2.5h5.5l3 3v8H4zM9.5 2.5v3h3',copy:'M5.5 5.5h8v8h-8zM3 10.5V3h7.5',trash:'M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.7 9h5.6l.7-9'};
const ic=(n,s=14)=>{let d=IC[n]||'',f=d[0]=='F';if(f)d=d.slice(1);return`<svg class="ic" width="${s}" height="${s}" viewBox="0 0 16 16" aria-hidden="true"><path d="${d}" ${f?'fill="currentColor"':'fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"'}/></svg>`};

const TC=window.TC;
if(!TC){const m=$('#sbmsg');if(m){m.className='err';m.innerHTML='<b>The audio engine (engine.js) failed to load. Reload the page or check the installation.</b>'}return}

const U={view:'arr',ln:false,br:true,q:'',brSel:null,previewing:null,drag:null,pending:false,active:null,ppb:20,meters:[],lv:{},mpk:0};
const S=()=>TC.state;
const tr=id=>S().tracks.find(t=>t.id===id);
const DN={filter:'Filter',drive:'Drive',delay:'Delay'};
const dname=t=>DN[t]||t.charAt(0).toUpperCase()+t.slice(1);
const dB=g=>g<=0.0005?'-inf':((g=20*Math.log10(g))>0?'+':'')+g.toFixed(1);
const panTxt=p=>Math.abs(p)<0.005?'C':(p<0?'L':'R')+Math.round(Math.abs(p)*100);
const barsTxt=b=>{const n=b/4;return(Number.isInteger(n)?n:n.toFixed(1))+(n==1?' bar':' bars')};

/* ---------- parameter helpers ---------- */
const spec=(type,k)=>(TC.params[type]||{})[k]||{min:0,max:1,step:.01,unit:'',label:k,default:0};
const isLog=(sp,k)=>k==='cutoff'||(sp.unit==='Hz'&&sp.min>0);
function norm(type,k,v){const p=spec(type,k);if(p.max===p.min)return 0;if(isLog(p,k))return clamp(Math.log(v/p.min)/Math.log(p.max/p.min),0,1);return clamp((v-p.min)/(p.max-p.min),0,1)}
function denorm(type,k,n){const p=spec(type,k);let v=isLog(p,k)?p.min*Math.pow(p.max/p.min,n):p.min+(p.max-p.min)*n;if(p.step>0)v=Math.round(v/p.step)*p.step;return clamp(+v.toFixed(6),p.min,p.max)}
function fmt(type,k,v){const p=spec(type,k);let s;
 if(p.unit==='Hz'&&v>=1000)return(v/1000).toFixed(v>=10000?1:2)+' kHz';
 const dec=p.step>0&&p.step<1?Math.min(3,Math.ceil(-Math.log10(p.step)-1e-9)):0;s=(+v).toFixed(dec);
 return p.unit?(p.unit==='%'?s+'%':s+' '+p.unit):s}
const pkey=(type,re)=>Object.keys(TC.params[type]||{}).find(k=>re.test(k));
const nval=(d,re)=>{const k=pkey(d.type,re);return k==null?null:norm(d.type,k,d.params[k])};

/* ---------- waveform ---------- */
function wavePath(peaks,w,h){peaks=peaks&&peaks.length?peaks:[0];const n=Math.max(8,Math.min(peaks.length,Math.round(w))),m=h/2,top=[],bot=[];
 for(let i=0;i<=n;i++){const a=Math.floor(i/n*peaks.length),b=Math.max(a+1,Math.floor((i+1)/n*peaks.length));let p=0;for(let j=a;j<b&&j<peaks.length;j++)p=Math.max(p,peaks[j]||0);
  const x=f1(i/n*w),y=clamp(p,0,1)*(m-1)+.4;top.push(x+' '+f1(m-y));bot.unshift(x+' '+f1(m+y))}
 return'M'+top.join('L')+'L'+bot.join('L')+'Z'}

/* ---------- knobs & device plots ---------- */
const arc=(x,y,r,a0,a1)=>{const p=a=>f1(x+r*Math.cos(a))+' '+f1(y+r*Math.sin(a));return`M${p(a0)}A${r} ${r} 0 ${a1-a0>Math.PI?1:0} 1 ${p(a1)}`};
function knobSvg(v,c,bi){const x=18,y=17,r=13,A=.75*Math.PI,Sw=1.5*Math.PI,a=A+Sw*v,m=A+Sw/2;
 return`<svg width="36" height="32" viewBox="0 0 36 32"><circle cx="${x}" cy="${y}" r="${r-3}" class="kb"/><path d="${arc(x,y,r,A,A+Sw)}" class="kt"/><path d="${bi?(v<.5?arc(x,y,r,a,m+.001):arc(x,y,r,m,a+.001)):arc(x,y,r,A,a+.001)}" stroke="${c}" class="kv"/><line x1="${f1(x+Math.cos(a)*2)}" y1="${f1(y+Math.sin(a)*2)}" x2="${f1(x+Math.cos(a)*(r-4.5))}" y2="${f1(y+Math.sin(a)*(r-4.5))}" class="kp"/></svg>`}
function knobInner(t,d,k){const p=spec(d.type,k),v=d.params[k];return knobSvg(norm(d.type,k,v),t.color,p.min<0&&p.max>0)+`<small>${esc(p.label||k)}</small><span>${esc(fmt(d.type,k,v))}</span>`}
const PW={filter:204,drive:160,delay:204},PH=84;
const pl=pts=>'M'+pts.map(p=>f1(p[0])+' '+f1(p[1])).join('L');
const scr=(w,h)=>`<rect x="0" y="0" width="${w}" height="${h}" rx="3" class="sc"/>`;
function plot(t,d){const W=PW[d.type]||180,H=PH,c=t.color,P=d.params;let o=scr(W,H);
 if(d.type==='filter'){const fk=pkey('filter',/cut|freq/i)||'cutoff',fc=P[fk]||1000,rk=pkey('filter',/res|^q$|peak/i),res=rk==null?0:(spec('filter',rk).unit==='dB'?(P[rk]||0)/14:norm('filter',rk,P[rk])),mk=pkey('filter',/mode|type|shape/i),mode=mk!=null?Math.round(P[mk]):0;
  const X=f=>4+Math.log10(f/20)/3*(W-8),Y=g=>18-g*(H-24)/48;
  [100,1e3,1e4].forEach(f=>o+=`<path d="M${f1(X(f))} 2V${H-2}" class="gl"/><text x="${f1(X(f))+2}" y="${H-4}" class="tt">${f>=1e3?f/1e3+'k':f}</text>`);o+=`<path d="M2 ${f1(Y(0))}H${W-2}" class="gl2"/>`;
  const pts=[];for(let i=0;i<=W-8;i+=2){const f=20*Math.pow(1000,i/(W-8)),r=f/fc;let g=mode===1?-10*Math.log10(1+Math.pow(1/r,4)):mode===2?-10*Math.log10(1+Math.pow((r-1/r)*1.5,2)):-10*Math.log10(1+Math.pow(r,4));g+=res*14*Math.exp(-Math.pow(Math.log2(r)*2.6,2));pts.push([4+i,clamp(Y(g),3,H-3)])}
  o+=`<path d="${pl(pts)}L${W-4} ${H-3}L4 ${H-3}Z" fill="${c}" fill-opacity=".18"/><path d="${pl(pts)}" stroke="${c}" stroke-width="1.6" fill="none"/><circle cx="${f1(X(clamp(fc,20,2e4)))}" cy="${f1(clamp(Y(res*14-3),4,H-4))}" r="3.5" fill="#fff" stroke="#0d0f11"/><text x="6" y="11" class="tt">${['LOW PASS','HIGH PASS','BAND PASS'][mode]||'FILTER'} · ${esc(fmt('filter',fk,fc))}</text>`}
 else if(d.type==='drive'){const a=nval(d,/drive|gain|amount|sat/i);const dr=1+(a==null?.5:a)*9,mx=nval(d,/mix|wet/i),mix=mx==null?1:mx,cx=W/2,cy=H/2;
  o+=`<path d="M2 ${cy}H${W-2}M${cx} 2V${H-2}" class="gl"/><path d="M4 ${H-4}L${W-4} 4" class="gl2" stroke-dasharray="2 2"/>`;const pts=[];
  for(let i=0;i<=60;i++){const x=i/30-1,y=mix*Math.tanh(x*dr)/Math.tanh(dr)+(1-mix)*x;pts.push([4+i/60*(W-8),cy-y*(cy-6)])}
  o+=`<path d="${pl(pts)}" stroke="${c}" stroke-width="1.8" fill="none"/><text x="6" y="11" class="tt">SOFT CLIP · ${f1(dr)}×</text>`}
 else if(d.type==='delay'){const tm=nval(d,/time|div|beat/i),fb=nval(d,/feed|fb|repeat/i),mx=nval(d,/mix|wet/i),sp=10+(tm==null?.5:tm)*34,fbv=fb==null?.5:fb,mix=mx==null?.5:mx,base=H-8;
  o+=`<path d="M2 ${base}H${W-2}" class="gl2"/>`;for(let i=0;i<12;i++){const x=10+i*sp;if(x>W-8)break;const h=(base-14)*(i?mix*Math.pow(fbv,i-1):1);o+=`<rect x="${f1(x)}" y="${f1(base-h)}" width="4" height="${f1(Math.max(1,h))}" rx="1" fill="${i?c:'#d6dae0'}" fill-opacity="${i?.85:1}"/>`}
  const tk=pkey('delay',/time|div|beat/i);o+=`<text x="${W-6}" y="11" class="tt" text-anchor="end">${tk?esc(fmt('delay',tk,d.params[tk])):''} · ECHOES</text>`}
 else{const ks=Object.keys(P);ks.forEach((k,i)=>{const n=norm(d.type,k,P[k]),w=(W-16)/Math.max(1,ks.length);o+=`<rect x="${f1(8+i*w)}" y="${f1(H-6-n*(H-14))}" width="${f1(w-6)}" height="${f1(n*(H-14))}" fill="${c}" fill-opacity=".6"/>`})}
 return o}
const plotTag=(t,d)=>`<svg class="plot" width="${PW[d.type]||180}" height="${PH}" data-plot>${plot(t,d)}</svg>`;

/* ---------- render ---------- */
function render(){if(U.drag){U.pending=true;return}U.pending=false;const s=S();
 document.title=(s.name?s.name+' — ':'')+'TrackCraft';
 $('#projName').textContent=s.name||'Untitled';$('#projName').title=s.name||'';
 if(U.brSel&&!tr(U.brSel))U.brSel=null;if(U.previewing&&!tr(U.previewing))U.previewing=null;
 sync();renderArrange();renderMixer();renderBrowser();renderDevices();sync();patch();transport();status()}

function arrange(){sync();renderArrange();sync();patch();transport()}
function computePpb(){const s=S(),w=$('#tl').clientWidth||900,span=Math.max(s.beats||0,16)+4;return clamp((w-24)/span,10,48)}

function renderArrange(){const s=S(),sel=s.selected,ppb=U.ppb=computePpb(),beats=Math.max(s.beats||0,16);
 $('#tcount').textContent=s.tracks.length+(s.tracks.length==1?' track':' tracks');
 $('#tracks').innerHTML=s.tracks.map((t,i)=>`<div class="trk${t.id===sel?' sel':''}" data-tid="${esc(t.id)}" title="Click to select ${esc(t.name)}"><div class="cb" style="background:${esc(t.color)}"></div><div class="in">
  <div class="r1"><span class="no">${i+1}</span><span class="ty">${ic('wave',11)}</span><span class="nm">${esc(t.name)}</span><button class="bt m${t.mute?' on':''}" data-ms="mute" title="Mute ${esc(t.name)}">M</button><button class="bt s${t.solo?' on':''}" data-ms="solo" title="Solo ${esc(t.name)}">S</button></div>
  <div class="r2"><input type="range" class="vol" data-f="volume" min="0" max="1.5" step="0.01" title="Volume (double-click resets to 0 dB)"><span class="db" data-dbl></span><input type="range" class="pan" data-f="pan" min="-1" max="1" step="0.01" title="Pan (double-click centres)"></div></div><div class="hm" title="Track level"><i data-m="${esc(t.id)}"></i></div></div>`).join('');
 $('#slots').innerHTML=s.tracks.map(t=>`<div class="lr" data-tid="${esc(t.id)}"><button class="sl${t.launched?' p':''}" data-launch style="background:${esc(t.color)}" title="Launch ${esc(t.name)} from its start on the next beat (click again to stop)"><em></em><span>${esc(t.name)}</span></button></div>`).join('');
 const cv=$('#cv');cv.style.setProperty('--ppb',ppb+'px');const W=(beats+4)*ppb;cv.style.width=Math.max(W,$('#tl').clientWidth)+'px';
 let r='',step=ppb*4<28?4:ppb*4<48?2:1;for(let b=0;b<=beats+4;b+=4){const bar=b/4+1;r+=`<div class="bar${(bar-1)%step?' q':''}" style="left:${f1(b*ppb)}px">${(bar-1)%step?'':`<span>${bar}</span>`}</div>`}
 r+=`<div class="lp${s.loop?'':' off'}" style="left:0;width:${f1((s.beats||0)*ppb)}px" title="Loop region (whole project)"></div><div class="end" style="left:${f1((s.beats||0)*ppb)}px" title="Project end"></div>`;$('#rul').innerHTML=r;
 const anySolo=s.tracks.some(t=>t.solo);
 $('#lanes').innerHTML=s.tracks.length?s.tracks.map((t,i)=>{const seg=Math.max(2,(t.length||1)*ppb),reps=clamp(t.repeats|0||1,1,64),w=seg*reps,dim=t.mute||(anySolo&&!t.solo);
  let reps_='';for(let k=1;k<reps;k++)reps_+=`<div class="rep" style="left:${f1(k*seg)}px"></div>`;
  let uses='';for(let k=0;k<reps;k++)uses+=`<use href="#wf${i}" x="${f1(k*seg)}"/>`;
  return`<div class="lane${t.id===sel?' sel':''}" data-tid="${esc(t.id)}"><div class="clip${t.id===sel?' sel':''}${dim?' mute':''}" data-clip style="left:${f1(t.start*ppb)}px;width:${f1(w)}px;background:${esc(t.color)}2e;border-color:${esc(t.color)}" title="${esc(t.name)} — drag to move (Alt for fine), drag right edge to set repeats"><div class="ch" style="background:${esc(t.color)}">${esc(t.name)}${reps>1?' ×'+reps:''}</div><svg width="${f1(w)}" height="29"><defs><path id="wf${i}" d="${wavePath(t.peaks,seg,29)}" fill="${esc(t.color)}"/></defs>${uses}</svg>${reps_}<div class="rh" data-rh title="Drag to change repeats (1–64)"></div></div></div>`}).join('')
  :`<div class="empty"><b>This project is empty.</b><br>Drag audio files here, use <b>Import</b>, or load the <b>Demo</b> project.</div>`;
 $('#ph').style.left=f1(TC.position()*ppb)+'px';syncScroll()}

function strip(t,s){const n=t.devices.length;let ins=t.devices.map(d=>`<button class="${d.enabled?'':'byp'}" data-byp="${esc(d.id)}" title="${dname(d.type)}: click to ${d.enabled?'bypass':'enable'}"><i style="background:${esc(t.color)}"></i>${dname(d.type)}</button>`).join('');for(let k=n;k<3;k++)ins+='<div>&mdash;</div>';
 return`<div class="st${t.id===s.selected?' sel':''}" data-tid="${esc(t.id)}" title="Click to select ${esc(t.name)}"><div class="sh" style="background:${esc(t.color)}">${esc(t.name)}</div><div class="lb"><span>INSERTS</span><span>${n}</span></div><div class="ins">${ins}</div>
 <div class="lb"><span>PAN</span><span class="pv2" data-panl></span></div><input type="range" class="pan" data-f="pan" min="-1" max="1" step="0.01" title="Pan (double-click centres)">
 <div class="fd"><input type="range" data-f="volume" min="0" max="1.5" step="0.01" title="Volume fader (double-click resets to 0 dB)"><div class="vm"><i data-m="${esc(t.id)}"></i></div></div>
 <div class="dbr" data-dbl></div><div class="bts"><button class="bt m${t.mute?' on':''}" data-ms="mute" title="Mute">M</button><button class="bt s${t.solo?' on':''}" data-ms="solo" title="Solo">S</button></div><div class="nm2">${esc(t.name)}</div></div>`}
function renderMixer(){const s=S();
 $('#strips').innerHTML=s.tracks.length?s.tracks.map(t=>strip(t,s)).join(''):'<div class="nomix">No tracks yet — import audio or load the Demo.</div>';
 $('#mstrip').innerHTML=`<div class="st mst"><div class="sh" style="background:var(--ac)">MASTER</div><div class="lb"><span>OUTPUT</span><span>ST</span></div><div class="fd"><input type="range" id="master2" data-master min="0" max="1.5" step="0.01" title="Master gain (double-click resets to 0 dB)"><div class="vm"><i data-m="masterL"></i></div><div class="vm"><i data-m="masterR"></i></div></div><div class="dbr" id="mdb2"></div><div class="nm2">Main Out</div></div>`}

function renderBrowser(){const s=S(),q=U.q.trim().toLowerCase(),list=s.tracks.filter(t=>!q||t.name.toLowerCase().includes(q));const cur=tr(U.brSel)||tr(s.selected)||s.tracks[0];
 $('#list').innerHTML=s.tracks.length?(list.length?list.map(t=>`<div class="li${cur&&t.id===cur.id?' on':''}" data-src="${esc(t.id)}" title="${esc(t.name)} — click to inspect, double-click to add a copy on a new lane">${ic(U.previewing===t.id?'spk':'wave',11)}<span>${esc(t.name)}</span><span class="x">${f1(t.length)}b</span><i class="sw" style="background:${esc(t.color)}"></i></div>`).join(''):'<div class="nolist">No samples match your search.</div>')
  :'<div class="nolist">No samples in this project yet.<br>Use <b>Import</b> or drag audio files onto the timeline.</div>';
 const pv=$('#pv');if(!cur){pv.innerHTML=`<div class="pvc"><button class="tg" data-import title="Import audio files">${ic('imp',12)}Import audio…</button></div>`;return}
 const sec=cur.buffer.duration.toFixed(2),on=U.previewing===cur.id;
 pv.innerHTML=`<h4><b title="${esc(cur.name)}">${esc(cur.name)}</b><span>${f1(cur.length)} beats · ${sec}s</span></h4><div class="pvw"><svg viewBox="0 0 240 58" preserveAspectRatio="none"><path d="${wavePath(cur.peaks,240,58)}" fill="${esc(cur.color)}"/>${[1,2,3].map(i=>`<path d="M${i*60} 0V58" stroke="#ffffff22" stroke-dasharray="2 2"/>`).join('')}</svg></div>
 <div class="pvc"><button class="pb${on?' on':''}" data-audition="${esc(cur.id)}" title="${on?'Stop audition':'Audition this sample on its own'}">${ic(on?'stop':'play',11)}${on?'Stop':'Audition'}</button><span class="sp"></span><button class="tg" data-copy="${esc(cur.id)}" title="Add a copy of this sample on a new lane">${ic('copy',12)}Add copy</button><button class="tg" data-import title="Import more audio files">${ic('imp',12)}</button></div>`}

function renderDevices(){const s=S(),t=tr(s.selected),ix=t?s.tracks.indexOf(t)+1:0;
 if(!t){$('#dvh').innerHTML='<b>Device Chain</b><span class="pth">Select a track to edit its effects</span>';$('#dvb').innerHTML='<div class="none">No track selected — click a track header, clip or mixer strip.</div>';return}
 $('#dvh').innerHTML=`<span class="cc" style="background:${esc(t.color)}"></span><b title="${esc(t.name)}">${esc(t.name)}</b><span class="pth">Track ${ix} · ${t.devices.length} device${t.devices.length==1?'':'s'} · ${f1(t.length)} beats × ${t.repeats}</span><span class="sp"></span><button class="hb" data-dup title="Duplicate this track">${ic('copy',11)}Duplicate</button><button class="hb danger" data-del title="Delete this track">${ic('trash',11)}Delete</button>`;
 const cards=t.devices.map(d=>{const ks=Object.keys(TC.params[d.type]||d.params);return`<div class="dev${d.enabled?'':' off'}" data-did="${esc(d.id)}" style="width:${(PW[d.type]||180)+16}px"><div class="dh"><button class="pw${d.enabled?' on':''}" data-pw title="${d.enabled?'Bypass':'Enable'} ${dname(d.type)}">${ic('pow',9)}</button><b>${dname(d.type)}</b><span>${d.enabled?'active':'bypassed'}</span><button class="x" data-rm title="Remove ${dname(d.type)}">${ic('x',10)}</button></div>${plotTag(t,d)}
  <div class="knobs">${ks.map(k=>`<div class="knob" tabindex="0" role="slider" data-p="${esc(k)}" aria-label="${esc(spec(d.type,k).label||k)}" title="${esc(spec(d.type,k).label||k)}: drag up/down (Shift = fine), scroll or arrow keys; double-click resets">${knobInner(t,d,k)}</div>`).join('')}</div></div>`});
 $('#dvb').innerHTML=cards.join('<div class="add"></div>')+`<div class="adds">${Object.keys(TC.params).map(ty=>`<button class="add-btn" data-addev="${esc(ty)}" title="Add a ${dname(ty)} to the end of this chain">${ic('plus',12)}${dname(ty)}</button>`).join('')}</div>`}

function sync(){$('#arr').classList.toggle('hide',U.view!='arr');$('#mix').classList.toggle('hide',U.view!='mix');$$('#tabs button').forEach(b=>b.classList.toggle('on',b.dataset.v==U.view));
 $('#ln').classList.toggle('hide',!U.ln);$('#br').classList.toggle('hide',!U.br);$('#tgL').classList.toggle('on',U.ln&&U.view=='arr');$('#tgB').classList.toggle('on',U.br);
 const any=S().tracks.some(t=>t.launched);$('#btnReturn').disabled=!any;
 U.meters=$$('[data-m]').map(el=>({el,id:el.dataset.m,h:el.closest('.mbar')?0:1}))}

/* in-place updates that never rebuild inputs */
function patch(){const s=S(),anySolo=s.tracks.some(t=>t.solo);
 $$('[data-tid]').forEach(row=>{const t=tr(row.dataset.tid);if(!t)return;
  row.querySelectorAll('input[data-f]').forEach(el=>{if(el!==U.active&&el.closest('[data-tid]')===row)el.value=t[el.dataset.f]});
  row.querySelectorAll('[data-dbl]').forEach(el=>{if(el.closest('[data-tid]')===row)el.textContent=dB(t.volume)+' dB'});
  row.querySelectorAll('[data-panl]').forEach(el=>el.textContent=panTxt(t.pan));
  row.querySelectorAll('[data-ms]').forEach(el=>{if(el.closest('[data-tid]')===row)el.classList.toggle('on',!!t[el.dataset.ms])});
  row.querySelectorAll('[data-byp]').forEach(button=>{
   const device=t.devices.find(d=>d.id===button.dataset.byp);
   if(device){button.classList.toggle('byp',!device.enabled);button.title=dname(device.type)+(device.enabled?' · bypass':' · enable')}
  });
  const sl=row.querySelector('[data-launch]');if(sl)sl.classList.toggle('p',!!t.launched);
  const cl=row.querySelector('[data-clip]');if(cl)cl.classList.toggle('mute',t.mute||(anySolo&&!t.solo))});
 const st=tr(s.selected);if(st)$$('#dvb .dev').forEach(card=>{const d=st.devices.find(x=>x.id===card.dataset.did);if(!d)return;
  card.classList.toggle('off',!d.enabled);const pw=card.querySelector('[data-pw]');pw.classList.toggle('on',!!d.enabled);pw.title=(d.enabled?'Bypass ':'Enable ')+dname(d.type);card.querySelector('.dh span').textContent=d.enabled?'active':'bypassed';
  card.querySelector('[data-plot]').innerHTML=plot(st,d);card.querySelectorAll('.knob').forEach(k=>{k.innerHTML=knobInner(st,d,k.dataset.p);k.setAttribute('aria-valuetext',fmt(d.type,k.dataset.p,d.params[k.dataset.p]))})});
 const mg=s.master;[$('#master'),$('#master2')].forEach(el=>{if(el&&el!==U.active)el.value=mg});$('#mdb').textContent=dB(mg)+' dB';const m2=$('#mdb2');if(m2)m2.textContent=dB(mg)+' dB';
 const b=$('#bpm');if(document.activeElement!==b)b.value=Math.round(s.bpm*100)/100;
 $('#plen').textContent=barsTxt(s.beats||0);$('#btnReturn').disabled=!s.tracks.some(t=>t.launched);
 const lp=$('#rul .lp');if(lp)lp.classList.toggle('off',!s.loop)}

function transport(){const s=S(),pb=$('#btnPlay');pb.classList.toggle('on',!!s.playing);pb.innerHTML=ic(s.playing?'pause':'play');pb.title=s.playing?'Pause (Space)':'Play (Space)';
 $('#btnLoop').classList.toggle('lit',!!s.loop);$('#btnLoop').title=s.loop?'Looping the whole project — click to disable':'Loop the whole project';
 const st=$('#sbstate');st.className=s.playing?'ok':'idle';st.innerHTML=s.playing?'&#9679; Playing':'&#9679; Stopped';
 const lp=$('#rul .lp');if(lp)lp.classList.toggle('off',!s.loop);$$('[data-launch]').forEach(el=>{const t=tr(el.closest('[data-tid]').dataset.tid);if(t)el.classList.toggle('p',!!t.launched)});
 $('#btnReturn').disabled=!s.tracks.some(t=>t.launched)}

const ERR=/error|fail|could not|couldn't|cannot|can't|unable|invalid|unsupported|not a/i;
function status(){if(U.previewing!==TC.previewId){U.previewing=TC.previewId;renderBrowser()}const s=S(),m=$('#sbmsg');$('#app').classList.toggle('busy',!!s.busy);
 if(s.busy){m.className='';m.innerHTML=`<span class="spin"></span><b>${esc(s.busy)}</b>`}else if(s.message){m.className=ERR.test(s.message)?'err':'';m.innerHTML=`<b>${esc(s.message)}</b>`;m.title=s.message}else{m.className='';m.innerHTML='<b>Ready</b>'}
 const t=tr(s.selected);$('#sbsel').textContent=t?'Selected: '+t.name:'';$('#sbinfo').textContent=`${s.tracks.length} tracks · ${Math.round(s.bpm*100)/100} BPM · 4/4`}

/* ---------- animation: playhead, LCD, meters ---------- */
function frame(){try{const s=S(),pos=TC.position()||0,ppb=U.ppb;
 const bar=Math.floor(pos/4)+1,bt=Math.floor(pos%4)+1,sx=Math.floor((pos%1)*4)+1;$('#pos').innerHTML=String(bar).padStart(3,'0')+'<em>.</em>'+bt+'<em>.</em>'+sx;
 const sec=pos*60/(s.bpm||120);$('#secs').textContent=Math.floor(sec/60)+':'+(sec%60).toFixed(1).padStart(4,'0');
 const x=pos*ppb,ph=$('#ph');ph.style.left=f1(x)+'px';
 if(s.playing&&!U.drag&&U.view=='arr'){const tl=$('#tl');if(x>tl.scrollLeft+tl.clientWidth-40||x<tl.scrollLeft)tl.scrollLeft=Math.max(0,x-60)}
 for(const m of U.meters){const raw=clamp(m.id===''?TC.level():TC.level(m.id),0,1),k=m.id,prev=U.lv[k]||0,v=raw>prev?raw:prev*.9+raw*.1;U.lv[k]=v;
  if(m.h)m.el.style.height=(v*100).toFixed(1)+'%';else m.el.style.width=(100-v*100).toFixed(1)+'%'}
 const ml=U.lv['']||0;U.mpk=Math.max(ml,U.mpk-.006);$('#mPeak').style.left='calc('+(U.mpk*100).toFixed(1)+'% - 2px)';
 }catch(e){console.error(e);return}requestAnimationFrame(frame)}

/* ---------- interaction ---------- */
const tidOf=el=>{const r=el&&el.closest('[data-tid]');return r?r.dataset.tid:null};
const beatAt=clientX=>Math.max(0,(clientX-$('#cv').getBoundingClientRect().left)/U.ppb);
function call(fn){try{const r=fn();if(r&&typeof r.catch=='function')r.catch(()=>{})}catch(e){const m=$('#sbmsg');m.className='err';m.innerHTML='<b>'+esc(e&&e.message||'Something went wrong')+'</b>'}}

document.addEventListener('click',e=>{const el=e.target;let b;
 if((b=el.closest('#tabs [data-v]'))){U.view=b.dataset.v;arrange();return}
 if(el.closest('#tgL')){U.ln=!U.ln||U.view!='arr';U.view='arr';arrange();return}
 if(el.closest('#tgB')){U.br=!U.br;arrange();return}
 if(el.closest('#btnPlay'))return call(()=>TC.play());
 if(el.closest('#btnStop'))return call(()=>{TC.stop();if(U.previewing){TC.preview(null);U.previewing=null;renderBrowser()}});
 if(el.closest('#btnHome'))return call(()=>TC.seek(0));
 if(el.closest('#btnLoop'))return call(()=>TC.setLoop(!S().loop));
 if(el.closest('#btnNew'))return call(()=>TC.newProject());
 if(el.closest('#btnDemo'))return call(()=>TC.demo());
 if(el.closest('#btnSave'))return call(()=>TC.save());
 if(el.closest('#btnExport'))return call(()=>TC.exportWav());
 if(el.closest('#btnOpen'))return $('#fOpen').click();
 if(el.closest('#btnImport,[data-import]'))return $('#fImport').click();
 if(el.closest('#btnReturn'))return call(()=>S().tracks.filter(t=>t.launched).forEach(t=>TC.launch(t.id)));
 if((b=el.closest('[data-ms]'))){const id=tidOf(b),t=tr(id);if(t)call(()=>TC.update(id,{[b.dataset.ms]:!t[b.dataset.ms]}));return}
 if(el.closest('[data-launch]'))return call(()=>TC.launch(tidOf(el)));
 if((b=el.closest('[data-byp]'))){const id=tidOf(b),t=tr(id),d=t&&t.devices.find(x=>x.id===b.dataset.byp);if(d)call(()=>TC.setDevice(id,d.id,{enabled:!d.enabled}));return}
 if((b=el.closest('[data-src]'))){U.brSel=b.dataset.src;renderBrowser();return}
 if((b=el.closest('[data-audition]'))){const id=b.dataset.audition,on=U.previewing===id;U.previewing=on?null:id;call(()=>TC.preview(on?null:id));renderBrowser();return}
 if((b=el.closest('[data-copy]')))return call(()=>TC.duplicate(b.dataset.copy));
 const sel=S().selected;
 if(el.closest('[data-dup]'))return sel&&call(()=>TC.duplicate(sel));
 if(el.closest('[data-del]'))return sel&&call(()=>TC.remove(sel));
 if((b=el.closest('[data-addev]')))return sel&&call(()=>TC.addDevice(sel,b.dataset.addev));
 if((b=el.closest('[data-pw]'))){const did=b.closest('[data-did]').dataset.did,d=tr(sel).devices.find(x=>x.id===did);if(d)call(()=>TC.setDevice(sel,did,{enabled:!d.enabled}));return}
 if((b=el.closest('[data-rm]')))return call(()=>TC.removeDevice(sel,b.closest('[data-did]').dataset.did));
 if(el.closest('input,button,.knob,[data-clip]'))return;
 const id=tidOf(el);if(id&&el.closest('#tracks,#lanes,#strips')&&id!==sel)call(()=>TC.select(id))});

document.addEventListener('dblclick',e=>{const el=e.target;
 if(el.matches('input[data-f]')){const id=tidOf(el),f=el.dataset.f;call(()=>TC.update(id,{[f]:f=='volume'?1:0}));return}
 if(el.matches('#master,[data-master]'))return call(()=>TC.setMaster(1));
 const s=el.closest('[data-src]');if(s)return call(()=>TC.duplicate(s.dataset.src));
 const k=el.closest('.knob');if(k){const t=tr(S().selected),did=k.closest('[data-did]').dataset.did,d=t&&t.devices.find(x=>x.id===did);if(d)call(()=>TC.setDevice(t.id,did,{[k.dataset.p]:spec(d.type,k.dataset.p).default}))}});

document.addEventListener('input',e=>{const el=e.target;
 if(el.matches('input[data-f]')){const id=tidOf(el);call(()=>TC.update(id,{[el.dataset.f]:+el.value}));return}
 if(el.matches('#master,[data-master]'))return call(()=>TC.setMaster(+el.value));
 if(el.id=='q'){U.q=el.value;renderBrowser()}});
document.addEventListener('pointerdown',e=>{if(e.target.matches('input[type=range]'))U.active=e.target},true);
const release=()=>{U.active=null};document.addEventListener('pointerup',release,true);document.addEventListener('change',e=>{if(e.target.matches('input[type=range]'))release()});

const bpm=$('#bpm');const applyBpm=()=>{const v=parseFloat(bpm.value);if(isFinite(v)&&v>0)call(()=>TC.setBpm(clamp(v,40,240)));else bpm.value=S().bpm};
bpm.addEventListener('change',applyBpm);bpm.addEventListener('keydown',e=>{e.stopPropagation();if(e.key=='Enter'){applyBpm();bpm.blur()}else if(e.key=='Escape'){bpm.value=S().bpm;bpm.blur()}});
$('#q').addEventListener('keydown',e=>e.stopPropagation());

$('#fImport').addEventListener('change',e=>{const f=Array.from(e.target.files||[]);e.target.value='';if(f.length)call(()=>TC.importFiles(f,Math.round(TC.position()||0)))});
$('#fOpen').addEventListener('change',e=>{const f=e.target.files&&e.target.files[0];e.target.value='';if(f)call(()=>TC.open(f))});

/* ruler seeking */
const rul=$('#rul');rul.addEventListener('pointerdown',e=>{rul.setPointerCapture(e.pointerId);call(()=>TC.seek(beatAt(e.clientX)));const mv=ev=>call(()=>TC.seek(beatAt(ev.clientX)));rul.addEventListener('pointermove',mv);rul.addEventListener('pointerup',()=>rul.removeEventListener('pointermove',mv),{once:true})});

/* clip move / repeat drag (committed on release) */
$('#lanes').addEventListener('pointerdown',e=>{const clip=e.target.closest('[data-clip]');if(!clip||e.button)return;const id=tidOf(clip),t=tr(id);if(!t)return;e.preventDefault();
 const rep=!!e.target.closest('[data-rh]'),seg=Math.max(2,t.length*U.ppb),x0=e.clientX,w0=clip.offsetWidth;let moved=false,val=rep?t.repeats:t.start;
 U.drag={id};clip.setPointerCapture(e.pointerId);
 const mv=ev=>{const dx=ev.clientX-x0;if(Math.abs(dx)>3)moved=true;if(!moved)return;
  if(rep){val=clamp(Math.round((w0+dx)/seg),1,64);clip.style.width=f1(val*seg)+'px'}
  else{const q=ev.altKey?.25:1;val=Math.max(0,Math.round((t.start+dx/U.ppb)/q)*q);clip.style.left=f1(val*U.ppb)+'px'}};
 const up=()=>{clip.removeEventListener('pointermove',mv);U.drag=null;
  if(moved)call(()=>TC.update(id,rep?{repeats:val}:{start:val}));else if(S().selected!==id)call(()=>TC.select(id));
  if(U.pending)render()};
 clip.addEventListener('pointermove',mv);clip.addEventListener('pointerup',up,{once:true});clip.addEventListener('pointercancel',up,{once:true})});

/* knobs: vertical drag, wheel, keys */
function knobCtx(k){const t=tr(S().selected),did=k.closest('[data-did]').dataset.did,d=t&&t.devices.find(x=>x.id===did);return d&&{t,d,p:k.dataset.p}}
function knobSet(c,n){const v=denorm(c.d.type,c.p,clamp(n,0,1));call(()=>TC.setDevice(c.t.id,c.d.id,{[c.p]:v}))}
$('#dvb').addEventListener('pointerdown',e=>{const k=e.target.closest('.knob');if(!k||e.button)return;const c=knobCtx(k);if(!c)return;e.preventDefault();k.focus();k.setPointerCapture(e.pointerId);
 const y0=e.clientY,n0=norm(c.d.type,c.p,c.d.params[c.p]);U.drag={knob:k};
 const mv=ev=>knobSet(c,n0+(y0-ev.clientY)/(ev.shiftKey?600:150));
 const up=()=>{k.removeEventListener('pointermove',mv);U.drag=null;if(U.pending)render()};
 k.addEventListener('pointermove',mv);k.addEventListener('pointerup',up,{once:true});k.addEventListener('pointercancel',up,{once:true})});
$('#dvb').addEventListener('wheel',e=>{const k=e.target.closest('.knob');if(!k)return;e.preventDefault();const c=knobCtx(k);if(c)knobSet(c,norm(c.d.type,c.p,c.d.params[c.p])+(e.deltaY<0?1:-1)*(e.shiftKey?.005:.02))},{passive:false});
$('#dvb').addEventListener('keydown',e=>{const k=e.target.closest('.knob');if(!k)return;const st={ArrowUp:1,ArrowRight:1,ArrowDown:-1,ArrowLeft:-1,PageUp:10,PageDown:-10}[e.key];if(!st)return;e.preventDefault();e.stopPropagation();const c=knobCtx(k);if(c)knobSet(c,norm(c.d.type,c.p,c.d.params[c.p])+st*.01)});

/* file drag & drop */
const tl=$('#tl');const hasFiles=e=>e.dataTransfer&&Array.from(e.dataTransfer.types||[]).includes('Files');
let dragDepth=0;
tl.addEventListener('dragenter',e=>{if(hasFiles(e)){dragDepth++;tl.classList.add('over')}});
tl.addEventListener('dragleave',()=>{if(--dragDepth<=0){dragDepth=0;tl.classList.remove('over')}});
window.addEventListener('dragover',e=>{if(hasFiles(e)){e.preventDefault();e.dataTransfer.dropEffect='copy'}});
window.addEventListener('drop',e=>{if(!hasFiles(e))return;e.preventDefault();dragDepth=0;tl.classList.remove('over');const files=Array.from(e.dataTransfer.files||[]);if(!files.length)return;
 const proj=files.find(f=>/\.trackcraft$/i.test(f.name));if(proj)return call(()=>TC.open(proj));
 const beat=e.target.closest&&e.target.closest('#tl')?Math.round(beatAt(e.clientX)):Math.round(TC.position()||0);call(()=>TC.importFiles(files,beat))});

/* scroll sync between timeline and header columns */
function syncScroll(){const y=tl.scrollTop;$('#tracks').scrollTop=y;$('#slots').scrollTop=y}
tl.addEventListener('scroll',syncScroll);
['#tracks','#slots'].forEach(s=>$(s).addEventListener('wheel',e=>{tl.scrollTop+=e.deltaY;e.preventDefault()},{passive:false}));
let rq=0;window.addEventListener('resize',()=>{cancelAnimationFrame(rq);rq=requestAnimationFrame(()=>{if(!U.drag)arrange()})});

/* static icons */
$$('i[data-i]').forEach(e=>e.outerHTML=ic(e.dataset.i));
$$('.fb[data-i]').forEach(b=>b.innerHTML=ic(b.dataset.i,13)+'<span class="lbl">'+esc(b.textContent.trim())+'</span>');
$$('#tracks,#slots').forEach(el=>el.style.paddingBottom='24px');$('#lanes').style.paddingBottom='24px';

TC.subscribe(kind=>{if(kind==='render')render();else if(kind==='value')patch();else if(kind==='transport'){transport();patch()}else if(kind==='status')status();else render()});
render();requestAnimationFrame(frame);
})();
