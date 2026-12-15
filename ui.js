/* TrackCraft UI — presentation layer. All behaviour goes through window.TC (engine.js). */
(function(){
'use strict';
const $=s=>document.querySelector(s),$$=s=>Array.from(document.querySelectorAll(s));
const f1=n=>(+n).toFixed(1);
const esc=s=>String(s==null?'':s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const clamp=(v,a,b)=>Math.max(a,Math.min(b,v));
const IC={play:'FM5 3.5v9l7-4.5z',pause:'FM4.5 3.5h2.6v9H4.5zM8.9 3.5h2.6v9H8.9z',stop:'FM4 4h8v8H4z',start:'FM3.5 4h1.6v8H3.5zM12.5 4v8L6.5 8z',loop:'M3 7.5V6a2 2 0 0 1 2-2h7M10 2l2 2-2 2M13 8.5V10a2 2 0 0 1-2 2H4M6 14l-2-2 2-2',arr:'M2 4h6M5 8h9M2 12h5M10 12h4',mix:'M4 2v12M8 2v12M12 2v12M2.5 10h3M6.5 5h3M10.5 8h3',grid:'M2.5 2.5h4v4h-4zM9.5 2.5h4v4h-4zM2.5 9.5h4v4h-4zM9.5 9.5h4v4h-4z',side:'M2 3h12v10H2zM10 3v10',wave:'M1.5 8h1.5l1-3 1.5 7 1.5-9 1.5 8 1.5-5 1 3h3',plus:'M8 3.5v9M3.5 8h9',pow:'M8 2.5v5M4.8 4.6a5 5 0 1 0 6.4 0',srch:'M7 3a4 4 0 1 0 .01 0zM10 10l3.5 3.5',fold:'M2 4.5h4l1.5 1.5H14v6.5H2z',star:'M8 2.5l1.7 3.5 3.8.5-2.8 2.6.7 3.8L8 11.1l-3.4 1.8.7-3.8L2.5 6.5l3.8-.5z',spk:'M2.5 6H5l3.5-3v10L5 10H2.5zM11 5.5a3.5 3.5 0 0 1 0 5',x:'M4.5 4.5l7 7M11.5 4.5l-7 7',save:'M3 2.5h8l2.5 2.5v8.5h-11zM5.5 2.5v3h4.5v-3M5 13.5v-4h6v4',dl:'M8 2.5v8M4.5 7.5 8 11l3.5-3.5M3 13.5h10',imp:'M8 10.5v-8M4.5 6 8 2.5 11.5 6M3 13.5h10',new:'M4 2.5h5.5l3 3v8H4zM9.5 2.5v3h3',copy:'M5.5 5.5h8v8h-8zM3 10.5V3h7.5',trash:'M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.7 9h5.6l.7-9',menu:'M3 4.5h10M3 8h10M3 11.5h10',undo:'M5.5 3 2.5 6l3 3M2.5 6h7a3.5 3.5 0 0 1 0 7H6',redo:'M10.5 3l3 3-3 3M13.5 6h-7a3.5 3.5 0 0 0 0 7H10',rec:'FM8 3.5a4.5 4.5 0 1 0 .01 0z',keys:'M2.5 3.5h11v9h-11zM5.5 3.5v5M8 3.5v5M10.5 3.5v5M5.5 8.5v4M8 8.5v4M10.5 8.5v4',metro:'M6 2.5h4l2.5 11h-9zM8 11 11.5 4.5M4.5 10.5h7',auto:'M2 12 6 6l3 3 5-6',up:'M4 10l4-4 4 4',down:'M4 6l4 4 4-4',pen:'M3 13l1-3.5 7-7 2.5 2.5-7 7zM9.5 4l2.5 2.5'};
const ic=(n,s=14)=>{let d=IC[n]||'',f=d[0]=='F';if(f)d=d.slice(1);return`<svg class="ic" width="${s}" height="${s}" viewBox="0 0 16 16" aria-hidden="true"><path d="${d}" ${f?'fill="currentColor"':'fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"'}/></svg>`};

const TC=window.TC;
if(!TC){const m=$('#sbmsg');if(m){m.className='err';m.innerHTML='<b>The audio engine (engine.js) failed to load. Reload the page or check the installation.</b>'}return}

const U={view:'arr',ln:false,br:true,bt:'proj',q:'',favOnly:false,panel:'dev',zoom:1,snap:1,drag:null,pending:false,active:null,ppb:20,meters:[],lv:{},mpk:0,dlg:null,menu:null,vel:.8,nlen:.25,oct:null};
const S=()=>TC.state;
const tr=id=>S().tracks.find(t=>t.id===id);
const has=n=>typeof TC[n]==='function';
const clipsOf=t=>t&&Array.isArray(t.clips)?t.clips:[];
function findClip(id){if(id==null)return null;for(const t of S().tracks)for(const c of clipsOf(t))if(c.id===id)return{t,c};return null}
const selClip=()=>findClip(S().clipId);
const span=c=>Math.max(.0625,(+c.duration||+c.length||1))*Math.max(1,c.repeats|0||1);
const nb=(v,d=3)=>{const r=Math.round(+v*Math.pow(10,d))/Math.pow(10,d);return Number.isFinite(r)?r:0};
const DN={filter:'Filter',drive:'Drive',delay:'Delay',eq:'EQ',compressor:'Compressor',comp:'Compressor',reverb:'Reverb',chorus:'Chorus',gate:'Gate',limiter:'Limiter'};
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
function plot(t,d){const W=pw(d),H=PH,c=t.color,P=d.params;let o=scr(W,H);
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
const pw=d=>PW[d.type]||clamp(Object.keys(TC.params[d.type]||d.params||{}).length*56,150,300);
const plotTag=(t,d)=>`<svg class="plot" width="${pw(d)}" height="${PH}" data-plot>${plot(t,d)}</svg>`;


/* ---------- clip waveform (offset / duration / reverse / gain aware) ---------- */
function clipPeaks(c,w){const src=c.peaks&&c.peaks.length?c.peaks:[0],L=Math.max(.0001,+c.length||+c.duration||1),n=src.length,k=Math.max(8,Math.min(600,Math.round(w))),out=new Array(k),g=clamp(+c.gain||1,0,4);
 const a=clamp((+c.offset||0)/L,0,1),b=((+c.offset||0)+(+c.duration||L))/L;
 for(let i=0;i<k;i++){let u0=a+(b-a)*i/k,u1=a+(b-a)*(i+1)/k;if(c.reverse){const t0=1-u1;u1=1-u0;u0=t0}let p=0;
  if(u1>0&&u0<1){const j0=Math.max(0,Math.floor(u0*n)),j1=Math.min(n,Math.max(j0+1,Math.ceil(u1*n)));for(let j=j0;j<j1;j++)p=Math.max(p,src[j]||0)}out[i]=Math.min(1,p*g)}
 return out}

/* ---------- menus & dialogs ---------- */
function openMenu(anchor,items){const m=$('#menu');U.menu={anchor,items};
 m.innerHTML=items.length?items.map((it,i)=>it==='hr'?'<hr>':it.none?`<div class="none">${esc(it.none)}</div>`:it.x?`<div class="mi"><button data-mi="${i}" title="${esc(it.title||'')}" style="flex:1;padding:0">${esc(it.label)}</button><button class="x2" data-mx="${i}" title="${esc(it.xTitle||'Remove')}">${ic('x',10)}</button></div>`:`<button data-mi="${i}" title="${esc(it.title||'')}"${it.disabled?' disabled':''}>${it.icon?ic(it.icon,12):''}${esc(it.label)}</button>`).join(''):'<div class="none">Nothing here</div>';
 m.classList.remove('hide');const r=anchor.getBoundingClientRect(),mw=m.offsetWidth,mh=m.offsetHeight;
 m.style.left=Math.max(4,Math.min(innerWidth-mw-4,r.left))+'px';m.style.top=(r.bottom+mh+4>innerHeight?Math.max(4,r.top-mh-4):r.bottom+3)+'px';
 const f=m.querySelector('button:not(:disabled)');if(f)f.focus()}
function closeMenu(){if(!U.menu)return;U.menu=null;$('#menu').classList.add('hide')}
const dlg=$('#dlg');
function openDlg(title,kind,draw,extra){U.dlg=Object.assign({kind,draw},extra||{});$('#dlgTitle').textContent=title;draw();if(!dlg.open)dlg.showModal()}
function closeDlg(){if(dlg.open)dlg.close()}
dlg.addEventListener('close',()=>{U.dlg=null;$('#dlgBody').innerHTML=''});
dlg.addEventListener('keydown',e=>{e.stopPropagation();if(e.key==='Enter'&&e.target.matches('input:not([type=checkbox]),select')){e.preventDefault();const p=$('#dlgBody .btn.pri');if(p)p.click()}});
function ask(title,label,value){return new Promise(res=>{let done=false;
 openDlg(title,'ask',()=>{$('#dlgBody').innerHTML=`<div class="form"><label for="askIn">${esc(label)}</label><input id="askIn" class="num" style="width:220px;font-family:inherit" maxlength="100" value="${esc(value||'')}"></div><div class="acts"><button type="button" class="btn" data-ask="0">Cancel</button><button type="button" class="btn pri" data-ask="1">OK</button></div>`;setTimeout(()=>{const i=$('#askIn');if(i){i.focus();i.select()}})},
  {resolve:v=>{if(!done){done=true;res(v)}}});
 dlg.addEventListener('close',()=>{if(!done){done=true;res(null)}},{once:true})})}

/* ---------- render ---------- */
function render(){if(U.drag){U.pending=true;return}U.pending=false;const s=S();
 document.title=(s.name?s.name+' — ':'')+'TrackCraft';
 $('#projName').textContent=s.name||'Untitled';$('#projName').title=s.name||'';
 sync();renderTools();renderArrange();renderMixer();renderBrowser();renderPanel();sync();patch();transport();status();
 if(U.dlg&&U.dlg.live)U.dlg.draw()}

function arrange(){sync();renderArrange();sync();patch();transport()}
function fitPpb(){const s=S(),w=$('#tl').clientWidth||900,sp=Math.max(s.beats||0,16)+4;return clamp((w-24)/sp,.01,48)}
function computePpb(){return clamp(fitPpb()*U.zoom,.01,400)}
const fmtB=b=>{b=+b||0;const bar=Math.floor(b/4)+1,bt=b%4;return bar+'.'+(Math.floor(bt)+1)+(bt%1?'+'+nb(bt%1,2):'')};

function renderTools(){const s=S(),sc=selClip(),r=s.range;
 $$('#tools [data-cmd]').forEach(b=>{const c=b.dataset.cmd,fn=c==='slice'?'slice':c;b.classList.toggle('hide',!has(fn));b.disabled=c==='paste'?!s.selected:!sc});
 $('#rngTxt').textContent=Array.isArray(r)?fmtB(r[0])+' → '+fmtB(r[1]):'—';$('#rngClr').disabled=!Array.isArray(r);$('#rngClip').disabled=!sc;
 $('#rngClr').closest('.grp').classList.toggle('hide',!has('setRange'));
 const mk=s.markers||[];$('#mkN').textContent=mk.length;$('#mkAdd').closest('.grp').classList.toggle('hide',!has('mark'));
 const vs=s.versions||[],vsel=$('#verSel');$('#verAdd').closest('.grp').classList.toggle('hide',!has('addVersion'));
 vsel.innerHTML=vs.length?vs.map((v,i)=>`<option value="${i}"${i===s.version?' selected':''}>${esc(v)}</option>`).join(''):'<option>Main</option>';vsel.disabled=vs.length<2;
 $('#addInst').classList.toggle('hide',!has('addInstrument'));$('#zVal').textContent=Math.round(U.zoom*100)+'%';
 const sn=$('#snap');if(document.activeElement!==sn)sn.value=String(U.snap)}

function laneClips(t,i,ppb,dim,selId){const cs=clipsOf(t);
 return cs.map((c,j)=>{const seg=Math.max(2,(+c.duration||+c.length||1)*ppb),reps=clamp(c.repeats|0||1,1,64),w=seg*reps,col=c.color||t.color,sel=c.id===selId;
  const fi=clamp((+c.fadeIn||0)*ppb,0,w),fo=clamp((+c.fadeOut||0)*ppb,0,w);let reps_='',uses='';
  for(let k=1;k<reps;k++)reps_+=`<div class="rep" style="left:${f1(k*seg)}px"></div>`;
  for(let k=0;k<reps;k++)uses+=`<use href="#wf${i}_${j}" x="${f1(k*seg)}"/>`;
  const tags=[reps>1?'×'+reps:'',+c.pitch?(c.pitch>0?'+':'')+c.pitch+'st':'',c.reverse?'rev':'',c.stretch?'stretch':''].filter(Boolean).join(' ');
  const fades=(fi>0.5?`<path d="M0 0H${f1(fi)}L0 29Z" fill="#000" fill-opacity=".45"/><path d="M0 29L${f1(fi)} 0" stroke="#fff" stroke-opacity=".7"/>`:'')+(fo>0.5?`<path d="M${f1(w)} 0H${f1(w-fo)}L${f1(w)} 29Z" fill="#000" fill-opacity=".45"/><path d="M${f1(w-fo)} 0L${f1(w)} 29" stroke="#fff" stroke-opacity=".7"/>`:'');
  return`<div class="clip${sel?' sel':''}${dim?' mute':''}" data-cid="${esc(c.id)}" style="left:${f1((+c.start||0)*ppb)}px;width:${f1(w)}px;background:${esc(col)}2e;border-color:${esc(col)};--fi:${f1(fi)}px;--fo:${f1(fo)}px" title="${esc(c.name||t.name)} — drag to move (also to another lane), Alt bypasses snap · left edge trims · right edge sets repeats, Shift+right edge trims length · corner squares set fades"><div class="ch" style="background:${esc(col)}">${esc(c.name||t.name)}${tags?`<i>${esc(tags)}</i>`:''}</div><svg width="${f1(w)}" height="29"><defs><path id="wf${i}_${j}" d="${wavePath(clipPeaks(c,seg),seg,29)}" fill="${esc(col)}"/></defs>${uses}${fades}</svg>${reps_}<div class="lh2" data-h="trim" title="Drag to trim the start"></div><div class="rh" data-h="rep" title="Drag to change repeats (Shift: trim length)"></div><div class="fh fi" data-h="fi" title="Fade in: drag"></div><div class="fh fo" data-h="fo" title="Fade out: drag"></div></div>`}).join('')}
function instBlock(t,ppb,dim){const ins=t.instrument;if(!ins||clipsOf(t).length)return'';const beats=+ins.beats||16,w=beats*ppb,notes=ins.notes||[];
 let lo=127,hi=0;for(const n of notes){lo=Math.min(lo,n.note);hi=Math.max(hi,n.note)}if(lo>hi){lo=48;hi=72}const rng=Math.max(1,hi-lo);
 const rects=notes.map(n=>`<rect x="${f1(n.beat*ppb)}" y="${f1(2+(hi-n.note)/rng*23)}" width="${f1(Math.max(1.5,n.duration*ppb-1))}" height="3" fill="${esc(t.color)}" fill-opacity="${f1(.4+.6*(n.velocity??.8))}"/>`).join('');
 return`<div class="clip inst${dim?' mute':''}" data-pattern style="left:0;width:${f1(w)}px;background:${esc(t.color)}22;border-color:${esc(t.color)}" title="${esc(ins.type)} pattern · ${beats} beats — double-click to edit notes"><div class="ch" style="background:${esc(t.color)}">${esc(ins.type)} pattern<i>${notes.length} notes · ${beats} beats</i></div><svg width="${f1(w)}" height="29">${rects}</svg></div>`}
function autoLine(t,W){const a=t.automation;if(!Array.isArray(a)||!a.length)return'';const pts=[...a].sort((x,y)=>x.beat-y.beat),y=v=>f1(46-clamp(v,0,1.5)/1.5*44);
 const d='M0 '+y(pts[0].value)+pts.map(p=>'L'+f1(p.beat*U.ppb)+' '+y(p.value)).join('')+'L'+f1(W)+' '+y(pts[pts.length-1].value);
 return`<svg class="auto" width="${f1(W)}" height="48"><path d="${d}" fill="none" stroke="#56d6c9" stroke-width="1.4" stroke-opacity=".85"/>${pts.map(p=>`<circle cx="${f1(p.beat*U.ppb)}" cy="${y(p.value)}" r="2.2" fill="#56d6c9"/>`).join('')}</svg>`}

function renderArrange(){const s=S(),sel=s.selected,ppb=U.ppb=computePpb(),beats=Math.max(s.beats||0,16),selId=s.clipId;
 $('#tcount').textContent=s.tracks.length+(s.tracks.length==1?' track':' tracks');
 const n=s.tracks.length;
 $('#tracks').innerHTML=s.tracks.map((t,i)=>{const au=Array.isArray(t.automation)&&t.automation.length;return`<div class="trk${t.id===sel?' sel':''}" data-tid="${esc(t.id)}" title="Click to select ${esc(t.name)}"><div class="cb" style="background:${esc(t.color)}"></div><div class="in">
  <div class="r1"><span class="no">${i+1}</span><span class="ty">${ic(t.instrument?'keys':'wave',11)}</span><span class="nm" data-nm title="Double-click to rename">${esc(t.name)}</span>${has('reorder')?`<span class="ord"><button class="bt" data-ord="-1" title="Move track up"${i?'':' disabled'}>▲</button><button class="bt" data-ord="1" title="Move track down"${i<n-1?'':' disabled'}>▼</button></span>`:''}${t.instrument?`<button class="bt i" data-pr title="Edit ${esc(t.instrument.type)} notes">${ic('keys',9)}</button>`:''}${has('setAuto')?`<button class="bt a${au?' on':''}" data-auto title="Volume automation${au?' ('+t.automation.length+' points)':''}">A</button>`:''}<button class="bt m${t.mute?' on':''}" data-ms="mute" title="Mute ${esc(t.name)}">M</button><button class="bt s${t.solo?' on':''}" data-ms="solo" title="Solo ${esc(t.name)}">S</button></div>
  <div class="r2"><input type="range" class="vol" data-f="volume" min="0" max="1.5" step="0.01" title="Volume (double-click resets to 0 dB)"><span class="db" data-dbl></span><input type="range" class="pan" data-f="pan" min="-1" max="1" step="0.01" title="Pan (double-click centres)"></div></div><div class="hm" title="Track level"><i data-m="${esc(t.id)}"></i></div></div>`}).join('');
 $('#slots').innerHTML=s.tracks.map(t=>`<div class="lr" data-tid="${esc(t.id)}"><button class="sl${t.launched?' p':''}" data-launch style="background:${esc(t.color)}" title="Launch ${esc(t.name)} on the next beat (click again to stop)"><em></em><span>${esc(t.name)}</span></button></div>`).join('');
 const nsc=Math.max(0,...s.tracks.map(t=>clipsOf(t).length));
 $('#scenes').innerHTML=has('scene')&&nsc?'<small>Scene</small>'+Array.from({length:Math.min(nsc,16)},(_,i)=>`<button data-scene="${i}" title="Launch clip ${i+1} on every track">${i+1}</button>`).join(''):'';
 const cv=$('#cv');cv.style.setProperty('--ppb',ppb+'px');const W=Math.max((beats+4)*ppb,$('#tl').clientWidth);cv.style.width=W+'px';
 let r='',step=ppb*4<14?8:ppb*4<28?4:ppb*4<48?2:1;for(let b=0;b<=beats+4;b+=4){const bar=b/4+1;r+=`<div class="bar${(bar-1)%step?' q':''}" style="left:${f1(b*ppb)}px">${(bar-1)%step?'':`<span>${bar}</span>`}</div>`}
 const rg=Array.isArray(s.range)?s.range:null;
 r+=`<div class="lp${s.loop?'':' off'}" style="left:${f1((rg?rg[0]:0)*ppb)}px;width:${f1((rg?rg[1]-rg[0]:s.beats||0)*ppb)}px" title="Loop region"></div><div class="end" style="left:${f1((s.beats||0)*ppb)}px" title="Project end"></div>`;
 if(rg)r+=`<div class="rg" style="left:${f1(rg[0]*ppb)}px;width:${f1((rg[1]-rg[0])*ppb)}px" title="Range ${fmtB(rg[0])} → ${fmtB(rg[1])}"></div>`;
 (s.markers||[]).forEach((m,i)=>r+=`<div class="mk" data-mk="${i}" style="left:${f1(m.beat*ppb)}px;max-width:${Math.max(8,Math.min(110,((s.markers[i+1]?.beat??beats+4)-m.beat)*ppb-2))}px" title="${esc(m.name)} — click to jump, double-click to remove">${esc(m.name)}</div>`);
 $('#rul').innerHTML=r;
 const rn=$('#rng');rn.classList.toggle('hide',!rg);if(rg){rn.style.left=f1(rg[0]*ppb)+'px';rn.style.width=f1((rg[1]-rg[0])*ppb)+'px'}
 const anySolo=s.tracks.some(t=>t.solo);
 $('#lanes').innerHTML=n?s.tracks.map((t,i)=>{const dim=t.mute||(anySolo&&!t.solo);return`<div class="lane${t.id===sel?' sel':''}" data-tid="${esc(t.id)}">${laneClips(t,i,ppb,dim,selId)}${instBlock(t,ppb,dim)}${autoLine(t,W)}</div>`}).join('')
  :`<div class="empty"><b>This project is empty.</b><br>Drag audio files here, use <b>Import</b>, add an <b>Instrument</b>, or load the <b>Demo</b> project.</div>`;
 $('#ph').style.left=f1(TC.position()*ppb)+'px';syncScroll()}

function strip(t,s){const n=t.devices.length;let ins=t.devices.map(d=>`<button class="${d.enabled?'':'byp'}" data-byp="${esc(d.id)}" title="${dname(d.type)}: click to ${d.enabled?'bypass':'enable'}"><i style="background:${esc(t.color)}"></i>${dname(d.type)}</button>`).join('');for(let k=n;k<3;k++)ins+='<div>&mdash;</div>';
 return`<div class="st${t.id===s.selected?' sel':''}" data-tid="${esc(t.id)}" title="Click to select ${esc(t.name)}"><div class="sh" style="background:${esc(t.color)}">${esc(t.name)}</div><div class="lb"><span>INSERTS</span><span>${n}</span></div><div class="ins">${ins}</div>
 <div class="lb"><span>SEND</span><span class="pv2" data-sendl></span></div><input type="range" class="pan" data-f="send" min="0" max="1" step="0.01" title="Reverb send (double-click resets)">
 <div class="lb"><span>PAN</span><span class="pv2" data-panl></span></div><input type="range" class="pan" data-f="pan" min="-1" max="1" step="0.01" title="Pan (double-click centres)">
 <div class="fd"><input type="range" data-f="volume" min="0" max="1.5" step="0.01" title="Volume fader (double-click resets to 0 dB)"><div class="vm"><i data-m="${esc(t.id)}"></i></div></div>
 <div class="dbr" data-dbl></div><div class="bts"><button class="bt m${t.mute?' on':''}" data-ms="mute" title="Mute">M</button><button class="bt s${t.solo?' on':''}" data-ms="solo" title="Solo">S</button><button class="bt${t.phase?' on':''}" data-ms="phase" title="Invert phase">Ø</button><button class="bt${t.mono?' on':''}" data-ms="mono" title="Sum to mono">1</button></div><div class="nm2">${esc(t.name)}</div></div>`}
function renderMixer(){const s=S();
 $('#strips').innerHTML=s.tracks.length?s.tracks.map(t=>strip(t,s)).join(''):'<div class="nomix">No tracks yet — import audio, add an instrument or load the Demo.</div>';
 $('#mstrip').innerHTML=`<div class="st mst"><div class="sh" style="background:var(--ac)">MASTER</div><div class="lb"><span>OUTPUT</span><span>ST</span></div><div class="fd"><input type="range" id="master2" data-master min="0" max="1.5" step="0.01" title="Master gain (double-click resets to 0 dB)"><div class="vm"><i data-m="masterL"></i></div><div class="vm"><i data-m="masterR"></i></div></div><div class="dbr" id="mdb2"></div><div class="nm2">Main Out</div></div>`}

const kb=n=>n<1024?n+' B':n<1048576?(n/1024).toFixed(0)+' KB':(n/1048576).toFixed(1)+' MB';
function renderBrowser(){const s=S(),q=U.q.trim().toLowerCase(),lib=U.bt==='lib',br=$('#br');br.classList.toggle('lib',lib);
 $$('#brTabs [data-bt]').forEach(b=>b.classList.toggle('on',b.dataset.bt===U.bt));$('#brTabs [data-bt=lib]').classList.toggle('hide',!has('scanFolder'));
 $('#favOnly').classList.toggle('on',U.favOnly);const pv=$('#pv');
 if(lib){const all=s.library||[],list=all.filter(x=>(!q||x.name.toLowerCase().includes(q))&&(!U.favOnly||x.favorite));
  $('#lh').innerHTML='<span>★</span><span>Name</span><span>Size</span><span></span><span></span>';
  $('#list').innerHTML=all.length?(list.length?list.map(x=>`<div class="li" data-lib="${esc(x.id)}" title="${esc(x.name)} — double-click to add to the project"><button class="st2${x.favorite?' on':''}" data-fav="${esc(x.id)}" title="${x.favorite?'Remove from':'Add to'} favourites">${x.favorite?'★':'☆'}</button><span>${esc(x.name)}</span><span class="x">${kb(+x.size||0)}</span><button class="mini" data-aud="${esc(x.id)}" title="Audition">${ic('play',10)}</button><button class="mini" data-addsmp="${esc(x.id)}" title="Add to the project as a new track">${ic('plus',11)}</button></div>`).join(''):'<div class="nolist">No samples match.</div>')
   :'<div class="nolist">Your library is empty.<br>Scan a folder of samples to browse, audition and favourite them here.</div>';
  pv.innerHTML=`<div class="pvc"><button class="tg" data-scan title="Choose a folder to scan for audio files">${ic('fold',12)}Scan folder…</button><span class="sp"></span><span class="x mo">${all.length} files · ${all.filter(x=>x.favorite).length} ★</span></div>`;return}
 $('#lh').innerHTML='<span></span><span>Clip</span><span>Len</span><span>Trk</span>';
 const rows=[];s.tracks.forEach((t,ti)=>clipsOf(t).forEach(c=>rows.push({t,c,ti})));const vis=rows.filter(r=>!q||(r.c.name||r.t.name).toLowerCase().includes(q));
 const cur=selClip();
 $('#list').innerHTML=rows.length?(vis.length?vis.map(({t,c,ti})=>`<div class="li${cur&&cur.c.id===c.id?' on':''}" data-csel="${esc(c.id)}" title="${esc(c.name||t.name)} on ${esc(t.name)} — click to select, double-click to duplicate">${ic('wave',11)}<span>${esc(c.name||t.name)}</span><span class="x">${f1(span(c))}b</span><span class="x">${ti+1}</span></div>`).join(''):'<div class="nolist">No clips match your search.</div>')
  :'<div class="nolist">No clips in this project yet.<br>Use <b>Import</b> or drag audio files onto the timeline.</div>';
 if(!cur){pv.innerHTML=`<div class="pvc"><button class="tg" data-import title="Import audio files">${ic('imp',12)}Import audio…</button></div>`;return}
 const {t,c}=cur,on=TC.previewId!=null&&(TC.previewId===c.id||TC.previewId===t.id),a=c.analysis;
 pv.innerHTML=`<h4><b title="${esc(c.name||t.name)}">${esc(c.name||t.name)}</b><span>${f1(+c.length||0)} beats${a?' · '+(a.bpm?Math.round(a.bpm)+' BPM':'')+(a.key?' · '+esc(a.key):''):''}</span></h4><div class="pvw"><svg viewBox="0 0 240 58" preserveAspectRatio="none"><path d="${wavePath(c.peaks,240,58)}" fill="${esc(c.color||t.color)}"/>${[1,2,3].map(i=>`<path d="M${i*60} 0V58" stroke="#ffffff22" stroke-dasharray="2 2"/>`).join('')}</svg></div>
 <div class="pvc">${has('preview')?`<button class="pb${on?' on':''}" data-audition title="${on?'Stop audition':'Audition this clip on its own'}">${ic(on?'stop':'play',11)}${on?'Stop':'Audition'}</button>`:''}<span class="sp"></span><button class="tg" data-copy="${esc(t.id)}" title="Duplicate this clip's track">${ic('copy',12)}Copy track</button><button class="tg" data-import title="Import more audio files">${ic('imp',12)}</button></div>`}

/* ---------- bottom panel: devices / clip ---------- */
function numIn(k,v,min,max,step,title){return`<input class="num" type="number" data-ce="${k}" value="${esc(v)}"${min!=null?` min="${min}"`:''}${max!=null?` max="${max}"`:''} step="${step}" title="${esc(title)}">`}
function renderPanel(){$$('#ptabs [data-p]').forEach(b=>b.classList.toggle('on',b.dataset.p===U.panel));if(U.panel==='clip')renderClipPanel();else renderDevices()}
function renderClipPanel(){const sc=selClip();
 if(!sc){$('#dvh').innerHTML='<b>Clip</b><span class="pth">Click a clip in the arrangement to edit it</span>';$('#dvb').innerHTML='<div class="none">No clip selected.</div>';return}
 const {t,c}=sc,col=c.color||t.color,L=+c.length||1,a=c.analysis,sb=c.sourceBpm??(a&&a.bpm)??'';
 $('#dvh').innerHTML=`<span class="cc" style="background:${esc(col)}"></span><b title="${esc(c.name||'')}">${esc(c.name||t.name)}</b><span class="pth">on ${esc(t.name)} · ${f1(span(c))} beats in arrangement</span><span class="sp"></span>${has('preview')?`<button class="hb" data-audition title="Audition this clip">${ic('play',10)}Preview</button>`:''}${has('setRange')?`<button class="hb" data-rclip title="Set the playback range to this clip">Range to clip</button>`:''}`;
 const W=300,H=74,x0=(+c.offset||0)/L*W,x1=Math.min(W,((+c.offset||0)+(+c.duration||L))/L*W);
 $('#dvb').innerHTML=`<div class="card" style="width:322px"><div class="dh"><b>Source</b><span>${f1(L)} beats${c.reverse?' · reversed':''}</span></div><svg class="cwav" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}"><path d="${wavePath(c.peaks,W,H)}" fill="${esc(col)}" fill-opacity=".35"${c.reverse?` transform="translate(${W} 0) scale(-1 1)"`:''}/><rect x="${f1(x0)}" y="0" width="${f1(Math.max(1,x1-x0))}" height="${H}" fill="${esc(col)}" fill-opacity=".16" stroke="${esc(col)}"/></svg><div class="bd" style="grid-template-columns:auto 1fr"><span class="k">Analysis</span><span class="ana">${a?(a.bpm?nb(a.bpm,1)+' BPM':'tempo ?')+' · '+(a.key?esc(a.key):'key ?'):'not analysed'}</span></div></div>
 <div class="card"><div class="dh"><b>Timing</b><span>beats</span></div><div class="bd">
  <label>Start</label>${numIn('start',nb(c.start),0,null,.25,'Clip start in beats')}
  <label>Offset</label>${numIn('offset',nb(c.offset),0,nb(L),.25,'Where playback starts inside the source, in beats')}
  <label>Duration</label>${numIn('duration',nb(c.duration),.0625,null,.25,'Length of one pass in beats')}
  <label>Repeats</label>${numIn('repeats',c.repeats|0||1,1,64,1,'Number of back-to-back passes')}</div></div>
 <div class="card"><div class="dh"><b>Sound</b><span>${dB(+(c.gain??1))} dB</span></div><div class="bd">
  <label>Gain</label>${numIn('gain',nb(c.gain??1),0,4,.05,'Linear clip gain (1 = 0 dB)')}
  <label>Fade in</label>${numIn('fadeIn',nb(c.fadeIn),0,null,.125,'Fade-in length in beats')}
  <label>Fade out</label>${numIn('fadeOut',nb(c.fadeOut),0,null,.125,'Fade-out length in beats')}
  <label>Pitch</label>${numIn('pitch',c.pitch|0,-24,24,1,'Transpose in semitones (−24 … 24)')}</div></div>
 <div class="card"><div class="dh"><b>Playback</b></div><div class="bd">
  <span class="k">Stretch</span><label class="chk" title="Follow project tempo (time-stretch) instead of playing at source speed"><input type="checkbox" data-ce="stretch"${c.stretch?' checked':''}>Warp to tempo</label>
  <span class="k">Reverse</span><label class="chk" title="Play the clip backwards"><input type="checkbox" data-ce="reverse"${c.reverse?' checked':''}>Reversed</label>
  <label>Source BPM</label>${numIn('sourceBpm',sb===''?'':nb(sb,2),30,300,.01,'Original tempo of the audio — used for stretching')}</div></div>`}

function renderDevices(){const s=S(),t=tr(s.selected),ix=t?s.tracks.indexOf(t)+1:0;
 if(!t){$('#dvh').innerHTML='<b>Device Chain</b><span class="pth">Select a track to edit its effects</span>';$('#dvb').innerHTML='<div class="none">No track selected — click a track header, clip or mixer strip.</div>';return}
 const nc=clipsOf(t).length,au=Array.isArray(t.automation)?t.automation.length:0;
 $('#dvh').innerHTML=`<span class="cc" style="background:${esc(t.color)}"></span><b title="${esc(t.name)}">${esc(t.name)}</b><span class="pth">Track ${ix} · ${nc} clip${nc==1?'':'s'} · ${t.devices.length} device${t.devices.length==1?'':'s'}</span><span class="sp"></span>${has('rename')?`<button class="hb" data-ren title="Rename this track">${ic('pen',11)}Rename</button>`:''}${has('reorder')?`<button class="hb sq" data-tord="-1" title="Move track up"${ix>1?'':' disabled'}>${ic('up',11)}</button><button class="hb sq" data-tord="1" title="Move track down"${ix<s.tracks.length?'':' disabled'}>${ic('down',11)}</button>`:''}<button class="hb" data-dup title="Duplicate this track">${ic('copy',11)}Duplicate</button><button class="hb danger" data-del title="Delete this track">${ic('trash',11)}Delete</button>`;
 const tc=`<div class="card" style="width:210px"><div class="dh"><b>Track</b><span>${t.instrument?esc(t.instrument.type)+' instrument':'audio'}</span></div><div class="bd">
  <label title="Shared reverb send level">Send</label><div class="row"><input type="range" data-tf="send" min="0" max="1" step="0.01" value="${+t.send||0}" title="Reverb send (double-click resets)" style="width:96px"><span class="val" data-sendl>${Math.round((+t.send||0)*100)}%</span></div>
  <span class="k">Polarity</span><label class="chk" title="Invert the track's phase"><input type="checkbox" data-tb="phase"${t.phase?' checked':''}>Invert Ø</label>
  <span class="k">Width</span><label class="chk" title="Sum the track to mono"><input type="checkbox" data-tb="mono"${t.mono?' checked':''}>Mono</label>
  ${has('setAuto')?`<span class="k">Volume</span><button class="hb" data-auto title="Edit volume automation">${ic('auto',11)}Automation${au?' ('+au+')':''}</button>`:''}
  ${t.instrument?`<span class="k">Notes</span><button class="hb" data-pr title="Open the piano roll">${ic('keys',11)}Piano roll</button>`:''}</div></div>`;
 const n=t.devices.length;
 const cards=t.devices.map((d,i)=>{const ks=Object.keys(TC.params[d.type]||d.params);return`<div class="dev${d.enabled?'':' off'}" data-did="${esc(d.id)}" style="width:${pw(d)+16}px"><div class="dh"><button class="pw${d.enabled?' on':''}" data-pw title="${d.enabled?'Bypass':'Enable'} ${dname(d.type)}">${ic('pow',9)}</button><b>${dname(d.type)}</b><span>${d.enabled?'active':'bypassed'}</span><span class="sp" style="flex:1"></span>${has('moveDevice')?`<button class="mv" data-dmv="-1" title="Move earlier in the chain"${i?'':' disabled'}>◀</button><button class="mv" data-dmv="1" title="Move later in the chain"${i<n-1?'':' disabled'}>▶</button>`:''}<button class="x" data-rm title="Remove ${dname(d.type)}" style="margin-left:0">${ic('x',10)}</button></div>${plotTag(t,d)}
  <div class="knobs">${ks.map(k=>`<div class="knob" tabindex="0" role="slider" data-p="${esc(k)}" aria-label="${esc(spec(d.type,k).label||k)}" title="${esc(spec(d.type,k).label||k)}: drag up/down (Shift = fine), scroll or arrow keys; double-click resets">${knobInner(t,d,k)}</div>`).join('')}</div></div>`});
 $('#dvb').innerHTML=tc+cards.join('<div class="add"></div>')+`<div class="adds"><button class="add-btn" data-addmenu title="Add a device to the end of this chain">${ic('plus',12)}Add device</button></div>`}

function sync(){$('#arr').classList.toggle('hide',U.view!='arr');$('#mix').classList.toggle('hide',U.view!='mix');$$('#tabs button').forEach(b=>b.classList.toggle('on',b.dataset.v==U.view));
 $('#ln').classList.toggle('hide',!U.ln);$('#br').classList.toggle('hide',!U.br);$('#tgL').classList.toggle('on',U.ln&&U.view=='arr');$('#tgB').classList.toggle('on',U.br);
 $('#btnReturn').disabled=!S().tracks.some(t=>t.launched);
 U.meters=$$('[data-m]').map(el=>({el,id:el.dataset.m,h:el.closest('.mbar')?0:1}))}

/* in-place updates that never rebuild inputs */
function patch(){const s=S(),anySolo=s.tracks.some(t=>t.solo);
 $$('[data-tid]').forEach(row=>{const t=tr(row.dataset.tid);if(!t)return;const own=el=>el.closest('[data-tid]')===row;
  row.querySelectorAll('input[data-f]').forEach(el=>{if(el!==U.active&&own(el))el.value=+t[el.dataset.f]||0});
  row.querySelectorAll('[data-dbl]').forEach(el=>{if(own(el))el.textContent=dB(t.volume)+' dB'});
  row.querySelectorAll('[data-panl]').forEach(el=>el.textContent=panTxt(t.pan));
  row.querySelectorAll('[data-sendl]').forEach(el=>el.textContent=Math.round((+t.send||0)*100)+'%');
  row.querySelectorAll('[data-ms]').forEach(el=>{if(own(el))el.classList.toggle('on',!!t[el.dataset.ms])});
  row.querySelectorAll('[data-byp]').forEach(button=>{const device=t.devices.find(d=>d.id===button.dataset.byp);
   if(device){button.classList.toggle('byp',!device.enabled);button.title=dname(device.type)+(device.enabled?' · bypass':' · enable')}});
  const sl=row.querySelector('[data-launch]');if(sl)sl.classList.toggle('p',!!t.launched);
  if(row.classList.contains('lane'))row.querySelectorAll('.clip').forEach(cl=>cl.classList.toggle('mute',t.mute||(anySolo&&!t.solo)))});
 const st=tr(s.selected);
 if(st&&U.panel==='dev'){const sd=$('#dvb [data-tf=send]');if(sd&&sd!==U.active)sd.value=+st.send||0;const sl=$('#dvb [data-sendl]');if(sl)sl.textContent=Math.round((+st.send||0)*100)+'%';
  $$('#dvb [data-tb]').forEach(el=>el.checked=!!st[el.dataset.tb]);
  $$('#dvb .dev').forEach(card=>{const d=st.devices.find(x=>x.id===card.dataset.did);if(!d)return;
  card.classList.toggle('off',!d.enabled);const pw_=card.querySelector('[data-pw]');pw_.classList.toggle('on',!!d.enabled);pw_.title=(d.enabled?'Bypass ':'Enable ')+dname(d.type);card.querySelector('.dh span').textContent=d.enabled?'active':'bypassed';
  card.querySelector('[data-plot]').innerHTML=plot(st,d);card.querySelectorAll('.knob').forEach(k=>{k.innerHTML=knobInner(st,d,k.dataset.p);k.setAttribute('aria-valuetext',fmt(d.type,k.dataset.p,d.params[k.dataset.p]))})})}
 const mg=s.master;[$('#master'),$('#master2')].forEach(el=>{if(el&&el!==U.active)el.value=mg});$('#mdb').textContent=dB(mg)+' dB';const m2=$('#mdb2');if(m2)m2.textContent=dB(mg)+' dB';
 const b=$('#bpm');if(document.activeElement!==b)b.value=Math.round(s.bpm*100)/100;
 $('#plen').textContent=barsTxt(s.beats||0);$('#btnReturn').disabled=!s.tracks.some(t=>t.launched);
 const lp=$('#rul .lp');if(lp)lp.classList.toggle('off',!s.loop)}

function transport(){const s=S(),pb=$('#btnPlay');pb.classList.toggle('on',!!s.playing);pb.innerHTML=ic(s.playing?'pause':'play');pb.title=s.playing?'Pause (Space)':'Play (Space)';
 const rg=Array.isArray(s.range);
 $('#btnLoop').classList.toggle('lit',!!s.loop);$('#btnLoop').title=s.loop?'Looping '+(rg?'the range':'the whole project')+' — click to disable':'Loop '+(rg?'the range':'the whole project');
 const lit=(id,on,fn,a,b)=>{const el=$(id);el.classList.toggle('hide',!has(fn));el.classList.toggle('lit',!!on);if(a)el.title=on?a:b};
 lit('#btnRec',s.recording,'record','Recording audio — click to stop','Record audio from the input device');
 lit('#btnMidiRec',s.midiRecording,'recordMidi','Recording MIDI — click to stop','Record MIDI notes into the selected instrument');
 lit('#btnClick',s.click,'setClick','Metronome on — click to mute','Metronome click');
 $('#btnUndo').disabled=!s.canUndo;$('#btnRedo').disabled=!s.canRedo;$('#btnUndo').classList.toggle('hide',!has('undo'));$('#btnRedo').classList.toggle('hide',!has('redo'));
 $('#btnRecover').classList.toggle('hide',!(s.recovery&&has('recover')));
 const st=$('#sbstate');st.className=s.recording||s.midiRecording?'err':s.playing?'ok':'idle';st.innerHTML=s.recording?'&#9679; Recording':s.midiRecording?'&#9679; MIDI recording':s.playing?'&#9679; Playing':'&#9679; Stopped';
 const lp=$('#rul .lp');if(lp)lp.classList.toggle('off',!s.loop);$$('[data-launch]').forEach(el=>{const t=tr(el.closest('[data-tid]').dataset.tid);if(t)el.classList.toggle('p',!!t.launched)});
 $('#btnReturn').disabled=!s.tracks.some(t=>t.launched)}

const ERR=/error|fail|could not|couldn't|cannot|can't|unable|invalid|unsupported|not a|denied/i;
function status(){const s=S(),m=$('#sbmsg');$('#app').classList.toggle('busy',!!s.busy);
 if(s.busy){m.className='';m.innerHTML=`<span class="spin"></span><b>${esc(s.busy)}</b>`}else if(s.message){m.className=ERR.test(s.message)?'err':'';m.innerHTML=`<b>${esc(s.message)}</b>`;m.title=s.message}else{m.className='';m.innerHTML='<b>Ready</b>'}
 const t=tr(s.selected),c=selClip();$('#sbsel').textContent=(t?'Track: '+t.name:'')+(c?' · Clip: '+(c.c.name||c.t.name):'');$('#sbinfo').textContent=`${s.tracks.length} tracks · ${Math.round(s.bpm*100)/100} BPM · 4/4`}

/* ---------- animation: playhead, LCD, meters ---------- */
function frame(){try{const s=S(),pos=TC.position()||0,ppb=U.ppb;
 const bar=Math.floor(pos/4)+1,bt=Math.floor(pos%4)+1,sx=Math.floor((pos%1)*4)+1;$('#pos').innerHTML=String(bar).padStart(3,'0')+'<em>.</em>'+bt+'<em>.</em>'+sx;
 const sec=pos*60/(s.bpm||120);$('#secs').textContent=Math.floor(sec/60)+':'+(sec%60).toFixed(1).padStart(4,'0');
 const x=pos*ppb,ph=$('#ph');ph.style.left=f1(x)+'px';
 if(s.playing&&!U.drag&&U.view=='arr'){const tl=$('#tl');if(x>tl.scrollLeft+tl.clientWidth-40||x<tl.scrollLeft)tl.scrollLeft=Math.max(0,x-60)}
 for(const m of U.meters){const raw=clamp(m.id===''?TC.level():TC.level(m.id),0,1),k=m.id,prev=U.lv[k]||0,v=raw>prev?raw:prev*.9+raw*.1;U.lv[k]=v;
  if(m.h)m.el.style.height=(v*100).toFixed(1)+'%';else m.el.style.width=(100-v*100).toFixed(1)+'%'}
 const ml=U.lv['']||0;U.mpk=Math.max(ml,U.mpk-.006);$('#mPeak').style.left='calc('+(U.mpk*100).toFixed(1)+'% - 2px)';
 }catch(e){console.error(e)}requestAnimationFrame(frame)}


/* ---------- dialogs ---------- */
function exportDlg(){const rg=Array.isArray(S().range);
 openDlg('Export','export',()=>{$('#dlgBody').innerHTML=`<div class="form">
  <label>WAV bit depth</label><div class="radios">${[16,24,32].map(b=>`<label class="chk"><input type="radio" name="bits" value="${b}"${b===24?' checked':''}>${b}-bit${b===32?' float':''}</label>`).join('')}</div>
  <label>Normalize</label><label class="chk"><input type="checkbox" id="exN">Normalize peak level</label>
  <label>Stems</label><label class="chk"><input type="checkbox" id="exS">One file per track</label>
  <label>Range</label><label class="chk" title="${rg?'Only render the playback range':'Set a range first (Shift+drag on the ruler)'}"><input type="checkbox" id="exR"${rg?'':' disabled'}>Only the selected range</label></div>
  <div class="acts">${has('exportMidi')?'<button type="button" class="btn" data-x="midi" title="Export instrument notes as a standard MIDI file">Export MIDI…</button>':''}<span class="sp" style="flex:1"></span><button type="button" class="btn" data-x="cancel">Cancel</button><button type="button" class="btn pri" data-x="wav">Export WAV</button></div>`})}
function settingsDlg(){openDlg('Audio settings','settings',()=>{$('#dlgBody').innerHTML='<div class="note">Looking for audio devices…</div>'});
 Promise.resolve().then(()=>TC.deviceList()).then(list=>{if(!U.dlg||U.dlg.kind!=='settings')return;list=list||[];const cur=S().audio||{};
  const opts=k=>'<option value="">System default</option>'+list.filter(d=>d.kind===k).map((d,i)=>`<option value="${esc(d.deviceId)}"${d.deviceId===cur[k==='audioinput'?'input':'output']?' selected':''}>${esc(d.label||(k==='audioinput'?'Input ':'Output ')+(i+1))}</option>`).join('');
  $('#dlgBody').innerHTML=`<div class="form"><label for="auIn">Input (recording)</label><select id="auIn">${opts('audioinput')}</select><label for="auOut">Output</label><select id="auOut">${opts('audiooutput')}</select></div>
  <div class="note">Device names appear after microphone access has been granted once. Output selection depends on browser support.</div>
  <div class="acts"><button type="button" class="btn" data-x="cancel">Cancel</button><button type="button" class="btn pri" data-x="audio">Apply</button></div>`})
 .catch(e=>{if(U.dlg&&U.dlg.kind==='settings')$('#dlgBody').innerHTML=`<div class="note">Could not list audio devices: ${esc(e&&e.message||e)}</div>`})}

/* automation editor */
function autoDlg(tid){const t=tr(tid);if(!t)return;U.aPts=null;
 openDlg('Volume automation — '+t.name,'auto',()=>drawAuto(tid),{live:true,tid})}
function drawAuto(tid){const t=tr(tid);if(!t){closeDlg();return}const s=S(),W=820,H=220,beats=Math.max(s.beats||0,16),px=W/beats;
 const pts=(U.aPts||[...(t.automation||[])]).slice().sort((a,b)=>a.beat-b.beat),y=v=>H-6-clamp(v,0,1.5)/1.5*(H-12);
 let g='';for(let b=0;b<=beats;b+=4)g+=`<path d="M${f1(b*px)} 0V${H}" stroke="#ffffff${b%16?'10':'26'}"/>${b%16?'':`<text x="${f1(b*px+3)}" y="11" fill="#646b75" font-size="9">${b/4+1}</text>`}`;
 g+=`<path d="M0 ${f1(y(1))}H${W}" stroke="#ffae52" stroke-opacity=".5" stroke-dasharray="4 3"/><text x="${W-4}" y="${f1(y(1)-3)}" text-anchor="end" fill="#ffae52" font-size="9">0 dB</text>`;
 if(pts.length){g+=`<path d="M0 ${f1(y(pts[0].value))}${pts.map(p=>'L'+f1(p.beat*px)+' '+f1(y(p.value))).join('')}L${W} ${f1(y(pts[pts.length-1].value))}" fill="none" stroke="#56d6c9" stroke-width="2"/>`;
  g+=pts.map((p,i)=>`<circle class="pt" data-pi="${i}" cx="${f1(p.beat*px)}" cy="${f1(y(p.value))}" r="5"><title>Beat ${nb(p.beat,2)} · ${dB(p.value)} dB — drag to move, double-click to remove</title></circle>`).join('')}
 $('#dlgBody').innerHTML=`<div class="prbar"><span class="fld">Track <b>${esc(t.name)}</b></span><span class="fld">Points <b>${pts.length}</b></span><span class="fld">Snap <b>${U.snap?U.snap+' beat':'off'}</b></span><span class="sp" style="flex:1"></span><button type="button" class="btn" data-x="aclear"${pts.length?'':' disabled'}>Clear all</button></div>
  <svg class="aed" id="aed" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" data-beats="${beats}">${g}</svg>
  <div class="note">Click to add a point, drag points to shape the volume curve (0 … +3.5 dB), double-click a point to remove it. Alt bypasses snap. Changes apply on release and can be undone.</div>`;
 U.aCtx={tid,pts,W,H,px,y}}
function autoPointer(e){const svg=e.target.closest('#aed');if(!svg||e.button)return;const C=U.aCtx;if(!C)return;e.preventDefault();
 const r=svg.getBoundingClientRect(),toB=ev=>{const b=clamp((ev.clientX-r.left)/C.px,0,1e4);return ev.altKey||!U.snap?nb(b,3):Math.round(b/U.snap)*U.snap},toV=ev=>nb(clamp((C.H-6-(ev.clientY-r.top))/(C.H-12)*1.5,0,1.5),3);
 const pts=C.pts.map(p=>({beat:p.beat,value:p.value}));let i=e.target.dataset&&e.target.dataset.pi!=null?+e.target.dataset.pi:-1;
 if(i<0){pts.push({beat:toB(e),value:toV(e)});i=pts.length-1}
 const p=pts[i];U.aPts=pts;U.drag={auto:true};drawAuto(C.tid);
 const mv=ev=>{p.beat=toB(ev);p.value=toV(ev);U.aPts=pts;drawAuto(C.tid)};
 const up=()=>{removeEventListener('pointermove',mv);removeEventListener('pointerup',up);U.drag=null;const out=pts.slice().sort((a,b)=>a.beat-b.beat);U.aPts=null;call(()=>TC.setAuto(C.tid,out));if(U.pending)render();else if(U.dlg&&U.dlg.kind==='auto')drawAuto(C.tid)};
 addEventListener('pointermove',mv);addEventListener('pointerup',up)}

/* piano roll */
const DRUMS=[[49,'Crash'],[46,'Open hat'],[42,'Closed hat'],[39,'Clap'],[50,'High tom'],[45,'Low tom'],[38,'Snare'],[36,'Kick']];
const NN=['C','C#','D','D#','E','F','F#','G','G#','A','A#','B'],nname=n=>NN[n%12]+(Math.floor(n/12)-1);
function prDlg(tid){const t=tr(tid);if(!t||!t.instrument)return;const ins=t.instrument,ns=ins.notes||[];
 if(ins.type!=='drums'){const lo=ns.length?Math.min(...ns.map(n=>n.note)):({bass:36}[ins.type]||60);U.oct=Math.floor(lo/12)*12}
 openDlg('Piano roll — '+t.name,'pr',()=>drawPr(tid),{live:true,tid})}
function prRows(ins){if(ins.type==='drums'){const rows=DRUMS.slice(),known=new Set(rows.map(r=>r[0]));(ins.notes||[]).forEach(n=>{if(!known.has(n.note)){known.add(n.note);rows.push([n.note,nname(n.note)])}});return rows.sort((a,b)=>b[0]-a[0])}
 const rows=[];for(let n=U.oct+24;n>=U.oct;n--)rows.push([n,nname(n)]);return rows}
function drawPr(tid){const t=tr(tid);if(!t||!t.instrument){closeDlg();return}const ins=t.instrument,beats=+ins.beats||16,cols=beats*4,cw=beats>=32?14:beats>=16?20:28,rh=16,KW=72,rows=prRows(ins),H=rows.length*rh,W=KW+cols*cw;
 const syn=ins.type!=='drums'&&ins.type!=='sampler',ri=new Map(rows.map((r,i)=>[r[0],i]));let g='';
 rows.forEach(([n,l],i)=>{const blk=ins.type!=='drums'&&NN[n%12].includes('#');g+=`<rect x="${KW}" y="${i*rh}" width="${cols*cw}" height="${rh}" class="${blk?'bk':'wk'}"/><rect x="0" y="${i*rh}" width="${KW-2}" height="${rh-1}" fill="${blk?'#25292e':'#30353c'}" data-key="${n}" style="cursor:pointer"><title>Preview ${esc(l)}</title></rect><text x="6" y="${i*rh+11.5}" class="${n%12===0?'kc':'kl'}" pointer-events="none">${esc(l)}</text>`});
 for(let c=0;c<=cols;c++)g+=`<path d="M${KW+c*cw} 0V${H}" class="${c%4?'gl':'gb'}"/>`;
 for(let i=0;i<=rows.length;i++)g+=`<path d="M${KW} ${i*rh}H${W}" class="gl"/>`;
 (ins.notes||[]).forEach(n=>{const i=ri.get(n.note);if(i==null)return;g+=`<rect class="nt" x="${f1(KW+n.beat*4*cw+1)}" y="${i*rh+2}" width="${f1(Math.max(4,n.duration*4*cw-2))}" height="${rh-4}" rx="2" fill="${esc(t.color)}" fill-opacity="${f1(.3+.7*clamp(n.velocity??.8,0,1))}" pointer-events="none"/>`});
 const out=ins.type!=='drums'&&(ins.notes||[]).some(n=>!ri.has(n.note));
 $('#dlgBody').innerHTML=`<div class="prbar"><span class="fld">Type <b>${esc(ins.type)}</b></span>
  <label class="fld" title="Pattern length">Length <select data-ins="beats">${[4,8,16,32].map(b=>`<option value="${b}"${b===beats?' selected':''}>${b} beats</option>`).join('')}</select></label>
  ${syn?`<label class="fld" title="Oscillator waveform">Wave <select data-ins="wave">${['sine','triangle','sawtooth','square'].map(w=>`<option${w===ins.wave?' selected':''}>${w}</option>`).join('')}</select></label>`:''}
  <label class="fld" title="Delay every second 16th note">Swing <input type="range" data-ins="swing" min="0" max="0.6" step="0.01" value="${+ins.swing||0}" style="width:80px"><b class="mo">${Math.round((+ins.swing||0)*100)}%</b></label>
  <label class="fld" title="Velocity for new notes (Shift+click a note to apply)">Velocity <input type="range" id="prVel" min="0.05" max="1" step="0.05" value="${U.vel}" style="width:70px"><b class="mo" id="prVelT">${Math.round(U.vel*100)}</b></label>
  <label class="fld" title="Length of new notes">Note <select id="prLen">${[[.25,'1/16'],[.5,'1/8'],[1,'1/4'],[2,'1/2'],[4,'1 bar']].map(([v,l])=>`<option value="${v}"${v===U.nlen?' selected':''}>${l}</option>`).join('')}</select></label>
  ${ins.type!=='drums'?`<label class="fld" title="Visible octave range">Octave <select id="prOct">${[0,1,2,3,4,5,6,7].map(o=>`<option value="${o*12+12}"${o*12+12===U.oct?' selected':''}>C${o}–C${o+2}</option>`).join('')}</select></label>`:''}
  <span class="sp" style="flex:1"></span>
  ${has('recordMidi')?`<button type="button" class="btn${S().midiRecording?' pri':''}" data-x="mrec" title="Record MIDI notes into this pattern">${S().midiRecording?'Stop rec':'Record'}</button>`:''}
  ${has('importMidi')?'<button type="button" class="btn" data-x="mimp" title="Import a MIDI file">Import…</button>':''}${has('exportMidi')?'<button type="button" class="btn" data-x="mexp" title="Export notes as MIDI">Export</button>':''}
  <button type="button" class="btn" data-x="pclear"${(ins.notes||[]).length?'':' disabled'} title="Remove all notes">Clear</button></div>
  <div class="prwrap"><svg class="pr" id="prg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">${g}</svg></div>
  <div class="note">Click a cell to add a note, click a note to remove it, Shift+click a note to set its velocity. Click a key name to preview.${out?' Some notes are outside the visible octaves.':''}</div>`;
 U.prCtx={tid,KW,cw,rh,rows,cols}}
function prClick(e){const svg=e.target.closest('#prg');if(!svg)return;const C=U.prCtx,t=tr(C.tid);if(!t||!t.instrument)return;
 const key=e.target.dataset&&e.target.dataset.key;if(key){call(()=>TC.note(+key,U.vel));return}
 const r=svg.getBoundingClientRect(),x=e.clientX-r.left-C.KW,row=Math.floor((e.clientY-r.top)/C.rh);if(x<0||row<0||row>=C.rows.length)return;
 const col=clamp(Math.floor(x/C.cw),0,C.cols-1),b=col/4,n=C.rows[row][0],notes=(t.instrument.notes||[]).map(o=>Object.assign({},o));
 const hit=notes.findIndex(o=>o.note===n&&b>=o.beat-1e-6&&b<o.beat+o.duration-1e-6);
 if(hit>=0){if(e.shiftKey)notes[hit].velocity=U.vel;else notes.splice(hit,1)}
 else{notes.push({beat:b,note:n,duration:Math.min(U.nlen,(+t.instrument.beats||16)-b),velocity:U.vel});if(has('note'))call(()=>TC.note(n,U.vel))}
 call(()=>TC.instrument(C.tid,{notes}))}

/* ---------- interaction ---------- */
const tidOf=el=>{const r=el&&el.closest('[data-tid]');return r?r.dataset.tid:null};
const beatAt=clientX=>Math.max(0,(clientX-$('#cv').getBoundingClientRect().left)/U.ppb);
const snapB=(b,ev)=>ev&&ev.altKey||!U.snap?Math.round(b*64)/64:Math.round(b/U.snap)*U.snap;
function call(fn){try{const r=fn();if(r&&typeof r.catch=='function')r.catch(e=>err(e))}catch(e){err(e)}}
function err(e){const m=$('#sbmsg');m.className='err';m.innerHTML='<b>'+esc(e&&e.message||'Something went wrong')+'</b>'}
function rename(tid){const t=tr(tid);if(!t||!has('rename'))return;const el=$(`#tracks [data-tid="${CSS.escape(tid)}"] [data-nm]`);
 if(!el){ask('Rename track','Track name',t.name).then(v=>{if(v&&v.trim())call(()=>TC.rename(tid,v.trim()))});return}
 U.drag={rename:true};el.innerHTML=`<input maxlength="100" value="${esc(t.name)}" aria-label="Track name">`;const i=el.firstChild;i.focus();i.select();let done=false;
 const fin=ok=>{if(done)return;done=true;U.drag=null;const v=i.value.trim();if(ok&&v&&v!==t.name)call(()=>TC.rename(tid,v));else render()};
 i.addEventListener('keydown',e=>{e.stopPropagation();if(e.key==='Enter')fin(true);else if(e.key==='Escape')fin(false)});i.addEventListener('blur',()=>fin(true));i.addEventListener('click',e=>e.stopPropagation())}
const clipCmd=c=>c==='slice'?()=>TC.slice(4):()=>TC[c]();
function moreMenu(btn){const s=S();openMenu(btn,[
 has('importMidi')&&{label:'Import MIDI file…',icon:'imp',act:()=>$('#fMidi').click()},
 has('exportMidi')&&{label:'Export MIDI',icon:'dl',act:()=>call(()=>TC.exportMidi())},'hr',
 has('scanFolder')&&{label:'Scan sample folder…',icon:'fold',act:()=>$('#fFolder').click()},
 {label:'Import audio files…',icon:'imp',act:()=>$('#fImport').click()},'hr',
 has('deviceList')&&has('setAudio')&&{label:'Audio settings…',icon:'spk',act:settingsDlg},
 ...TC.commands().map(({label,run})=>({label,act:()=>call(run)})),
 has('recover')&&s.recovery&&{label:'Recover autosaved session',icon:'undo',act:()=>call(()=>TC.recover())}].filter(Boolean).filter((x,i,a)=>x!=='hr'||(i>0&&a[i-1]!=='hr'&&i<a.length-1)))}
function instMenu(btn){const sc=selClip();openMenu(btn,[['synth','Synth'],['bass','Bass'],['pad','Pad'],['drums','Drum machine'],['sampler','Sampler (from selected clip)']].map(([k,l])=>({label:l,icon:k==='drums'?'grid':'keys',disabled:k==='sampler'&&!sc,title:k==='sampler'&&!sc?'Select an audio clip first':'Add a '+l.toLowerCase()+' track',act:()=>call(()=>TC.addInstrument(k))})))}
function markerMenu(btn){const mk=S().markers||[];openMenu(btn,mk.length?mk.map((m,i)=>({label:fmtB(m.beat)+'  '+m.name,title:'Jump to '+m.name,act:()=>call(()=>TC.jumpMarker(i)),x:()=>call(()=>TC.removeMarker(i)),xTitle:'Remove marker'})):[{none:'No markers — use “+ Marker” to add one at the playhead'}])}
function deviceMenu(btn,tid){openMenu(btn,Object.keys(TC.params).map(ty=>({label:dname(ty),icon:'plus',title:'Add '+dname(ty)+' to the end of the chain',act:()=>call(()=>TC.addDevice(tid,ty))})))}

document.addEventListener('click',e=>{const el=e.target;let b;
 if((b=el.closest('#menu [data-mi],#menu [data-mx]'))){const it=U.menu&&U.menu.items[+(b.dataset.mi??b.dataset.mx)];closeMenu();if(it)(b.dataset.mx!=null?it.x:it.act)();return}
 if(U.menu){const a=U.menu.anchor;closeMenu();if(a&&a.contains(el))return}
 if((b=el.closest('#dlgBody [data-ask]'))){const ok=b.dataset.ask==='1',v=ok?$('#askIn').value:null,d=U.dlg;closeDlg();if(d&&d.resolve)d.resolve(v);return}
 if((b=el.closest('#dlgBody [data-x]'))){const x=b.dataset.x,d=U.dlg;
  if(x==='cancel')return closeDlg();
  if(x==='wav'){const o={bits:+(($('#dlgBody input[name=bits]:checked')||{}).value||24),normalize:$('#exN').checked,stems:$('#exS').checked,range:$('#exR').checked};closeDlg();return call(()=>TC.exportWav(o))}
  if(x==='midi'){closeDlg();return call(()=>TC.exportMidi())}
  if(x==='audio'){const o={input:$('#auIn').value,output:$('#auOut').value};closeDlg();return call(()=>TC.setAudio(o))}
  if(x==='aclear')return d&&call(()=>TC.setAuto(d.tid,[]));
  if(x==='pclear')return d&&call(()=>TC.instrument(d.tid,{notes:[]}));
  if(x==='mrec'){if(d&&S().selected!==d.tid)TC.select(d.tid);return call(()=>TC.recordMidi())}
  if(x==='mimp')return $('#fMidi').click();
  if(x==='mexp')return call(()=>TC.exportMidi());
  return}
 if(el.closest('#prg'))return prClick(e);
 if(el.closest('#dlg'))return;
 if((b=el.closest('#tabs [data-v]'))){U.view=b.dataset.v;arrange();return}
 if((b=el.closest('#ptabs [data-p]'))){U.panel=b.dataset.p;renderPanel();patch();return}
 if((b=el.closest('#brTabs [data-bt]'))){U.bt=b.dataset.bt;renderBrowser();return}
 if(el.closest('#favOnly')){U.favOnly=!U.favOnly;renderBrowser();return}
 if(el.closest('#tgL')){U.ln=!U.ln||U.view!='arr';U.view='arr';arrange();return}
 if(el.closest('#tgB')){U.br=!U.br;arrange();return}
 if(el.closest('#btnPlay'))return call(()=>TC.play());
 if(el.closest('#btnStop'))return call(()=>{TC.stop();if(TC.previewId!=null&&has('preview'))TC.preview(null)});
 if(el.closest('#btnHome'))return call(()=>TC.seek(0));
 if(el.closest('#btnLoop'))return call(()=>TC.setLoop(!S().loop));
 if(el.closest('#btnRec'))return call(()=>TC.record());
 if(el.closest('#btnMidiRec'))return call(()=>TC.recordMidi());
 if(el.closest('#btnClick'))return call(()=>TC.setClick(!S().click));
 if(el.closest('#btnUndo'))return call(()=>TC.undo());
 if(el.closest('#btnRedo'))return call(()=>TC.redo());
 if(el.closest('#btnRecover'))return call(()=>TC.recover());
 if(el.closest('#btnNew'))return call(()=>TC.newProject());
 if(el.closest('#btnDemo'))return call(()=>TC.demo());
 if(el.closest('#btnSave'))return call(()=>TC.save());
 if(el.closest('#btnExport'))return exportDlg();
 if((b=el.closest('#btnMore')))return moreMenu(b);
 if(el.closest('#btnOpen'))return $('#fOpen').click();
 if(el.closest('#btnImport,[data-import]'))return $('#fImport').click();
 if(el.closest('[data-scan]'))return $('#fFolder').click();
 if(el.closest('#btnReturn'))return call(()=>has('returnAll')?TC.returnAll():S().tracks.filter(t=>t.launched).forEach(t=>TC.launch(t.id)));
 if((b=el.closest('[data-scene]')))return call(()=>TC.scene(+b.dataset.scene));
 if((b=el.closest('#tools [data-cmd]')))return call(clipCmd(b.dataset.cmd));
 if(el.closest('#zIn'))return zoomBy(1.5);
 if(el.closest('#zOut'))return zoomBy(1/1.5);
 if(el.closest('#zFit')){U.zoom=1;arrange();renderTools();return}
 if(el.closest('#rngClip,[data-rclip]')){const sc=selClip();if(sc)call(()=>TC.setRange(+sc.c.start||0,(+sc.c.start||0)+span(sc.c)));return}
 if(el.closest('#rngClr'))return call(()=>TC.setRange(null));
 if(el.closest('#mkAdd')){ask('Add marker','Marker name','Marker '+((S().markers||[]).length+1)).then(v=>{if(v&&v.trim())call(()=>TC.mark(v.trim()))});return}
 if((b=el.closest('#mkMenu')))return markerMenu(b);
 if(el.closest('#verAdd')){ask('New arrangement version','Version name','Version '+((S().versions||[]).length+1)).then(v=>{if(v&&v.trim())call(()=>TC.addVersion(v.trim()))});return}
 if((b=el.closest('#addInst')))return instMenu(b);
 if((b=el.closest('[data-ms]'))){const id=tidOf(b),t=tr(id);if(t)call(()=>TC.update(id,{[b.dataset.ms]:!t[b.dataset.ms]}));return}
 if((b=el.closest('[data-ord]'))){const id=tidOf(b);return call(()=>TC.reorder(id,+b.dataset.ord))}
 if((b=el.closest('[data-auto]'))){const id=tidOf(b)||S().selected;return id&&autoDlg(id)}
 if((b=el.closest('[data-pr]'))){const id=tidOf(b)||S().selected;return id&&prDlg(id)}
 if(el.closest('[data-launch]'))return call(()=>TC.launch(tidOf(el)));
 if((b=el.closest('[data-byp]'))){const id=tidOf(b),t=tr(id),d=t&&t.devices.find(x=>x.id===b.dataset.byp);if(d)call(()=>TC.setDevice(id,d.id,{enabled:!d.enabled}));return}
 if((b=el.closest('[data-csel]')))return call(()=>TC.selectClip(b.dataset.csel));
 if((b=el.closest('[data-fav]')))return call(()=>TC.favorite(b.dataset.fav));
 if((b=el.closest('[data-aud]')))return call(()=>TC.auditionSample(b.dataset.aud));
 if((b=el.closest('[data-addsmp]')))return call(()=>TC.addSample(b.dataset.addsmp));
 if(el.closest('[data-audition]')){const sc=selClip();if(!sc)return;const on=TC.previewId!=null&&(TC.previewId===sc.c.id||TC.previewId===sc.t.id);return call(()=>on?TC.preview(null):TC.preview(sc.t.id,sc.c.id))}
 if((b=el.closest('[data-copy]')))return call(()=>TC.duplicate(b.dataset.copy));
 const sel=S().selected;
 if(el.closest('[data-ren]'))return sel&&rename(sel);
 if((b=el.closest('[data-tord]')))return sel&&call(()=>TC.reorder(sel,+b.dataset.tord));
 if(el.closest('[data-dup]'))return sel&&call(()=>TC.duplicate(sel));
 if(el.closest('[data-del]'))return sel&&call(()=>TC.remove(sel));
 if((b=el.closest('[data-addmenu]')))return sel&&deviceMenu(b,sel);
 if((b=el.closest('[data-dmv]')))return sel&&call(()=>TC.moveDevice(sel,b.closest('[data-did]').dataset.did,+b.dataset.dmv));
 if((b=el.closest('[data-pw]'))){const did=b.closest('[data-did]').dataset.did,d=tr(sel).devices.find(x=>x.id===did);if(d)call(()=>TC.setDevice(sel,did,{enabled:!d.enabled}));return}
 if((b=el.closest('[data-rm]')))return call(()=>TC.removeDevice(sel,b.closest('[data-did]').dataset.did));
 if((b=el.closest('#rul [data-mk]')))return call(()=>TC.jumpMarker(+b.dataset.mk));
 if(el.closest('input,button,select,label,.knob,[data-cid],[data-pattern]'))return;
 const id=tidOf(el);if(id&&el.closest('#tracks,#lanes,#strips')){if(U.panel!=='dev'&&el.closest('#tracks,#strips')){U.panel='dev'}if(id!==sel)call(()=>TC.select(id));else renderPanel()}});

document.addEventListener('dblclick',e=>{const el=e.target;let b;
 if(el.closest('#dlg'))return;
 if(el.matches('input[data-f],input[data-tf]')){const id=tidOf(el)||S().selected,f=el.dataset.f||el.dataset.tf;call(()=>TC.update(id,{[f]:f=='volume'?1:0}));return}
 if(el.matches('#master,[data-master]'))return call(()=>TC.setMaster(1));
 if((b=el.closest('#tracks [data-nm]')))return rename(tidOf(b));
 if((b=el.closest('#rul [data-mk]')))return call(()=>TC.removeMarker(+b.dataset.mk));
 if((b=el.closest('[data-pattern]')))return prDlg(tidOf(b));
 if((b=el.closest('[data-cid]'))){const t=tr(tidOf(b));if(t&&t.instrument)return prDlg(t.id);U.panel='clip';renderPanel();return}
 if((b=el.closest('[data-csel]')))return call(()=>TC.duplicateClip());
 if((b=el.closest('[data-lib]')))return call(()=>TC.addSample(b.dataset.lib));
 const k=el.closest('.knob');if(k){const t=tr(S().selected),did=k.closest('[data-did]').dataset.did,d=t&&t.devices.find(x=>x.id===did);if(d)call(()=>TC.setDevice(t.id,did,{[k.dataset.p]:spec(d.type,k.dataset.p).default}))}});

document.addEventListener('input',e=>{const el=e.target;
 if(el.matches('input[data-f]')){const id=tidOf(el);call(()=>TC.update(id,{[el.dataset.f]:+el.value}));return}
 if(el.matches('input[data-tf]')){const id=S().selected;call(()=>TC.update(id,{[el.dataset.tf]:+el.value}));return}
 if(el.matches('#master,[data-master]'))return call(()=>TC.setMaster(+el.value));
 if(el.id==='prVel'){U.vel=+el.value;$('#prVelT').textContent=Math.round(U.vel*100);return}
 if(el.matches('[data-ins=swing]')){el.nextElementSibling.textContent=Math.round(+el.value*100)+'%';return}
 if(el.id=='q'){U.q=el.value;renderBrowser()}});
document.addEventListener('change',e=>{const el=e.target;
 if(el.matches('[data-ce]')){const sc=selClip();if(!sc)return;const k=el.dataset.ce;let v;
  if(el.type==='checkbox')v=el.checked;else{if(el.value.trim()==='')return;v=+el.value;if(!Number.isFinite(v)){renderPanel();return}if(el.min!=='')v=Math.max(+el.min,v);if(el.max!=='')v=Math.min(+el.max,v)}
  return call(()=>TC.editClip(sc.c.id,{[k]:v}))}
 if(el.matches('[data-tb]')){const id=S().selected;return id&&call(()=>TC.update(id,{[el.dataset.tb]:el.checked}))}
 if(el.matches('[data-ins]')){const d=U.dlg;if(!d)return;const k=el.dataset.ins;return call(()=>TC.instrument(d.tid,{[k]:k==='wave'?el.value:+el.value}))}
 if(el.id==='prLen'){U.nlen=+el.value;return}
 if(el.id==='prOct'){U.oct=+el.value;if(U.dlg)drawPr(U.dlg.tid);return}
 if(el.id==='snap'){U.snap=+el.value;return}
 if(el.id==='verSel'){return call(()=>TC.switchVersion(+el.value))}});
document.addEventListener('keydown',e=>{
 if(e.key==='Escape'&&U.menu){closeMenu();e.preventDefault()}
 if(e.key==='Enter'&&e.target.matches('.num[data-ce]'))e.target.blur()},true);
document.addEventListener('pointerdown',e=>{if(e.target.matches('input[type=range]'))U.active=e.target;if(e.target.closest('#aed'))autoPointer(e)},true);
const release=()=>{U.active=null};document.addEventListener('pointerup',release,true);document.addEventListener('change',e=>{if(e.target.matches('input[type=range]'))release()});

const bpm=$('#bpm');const applyBpm=()=>{const v=parseFloat(bpm.value);if(isFinite(v)&&v>0)call(()=>TC.setBpm(clamp(v,40,240)));else bpm.value=S().bpm};
bpm.addEventListener('change',applyBpm);bpm.addEventListener('keydown',e=>{e.stopPropagation();if(e.key=='Enter'){applyBpm();bpm.blur()}else if(e.key=='Escape'){bpm.value=S().bpm;bpm.blur()}});

$('#fImport').addEventListener('change',e=>{const f=Array.from(e.target.files||[]);e.target.value='';if(f.length)call(()=>TC.importFiles(f,Math.round(TC.position()||0)))});
$('#fOpen').addEventListener('change',e=>{const f=e.target.files&&e.target.files[0];e.target.value='';if(f)call(()=>TC.open(f))});
$('#fMidi').addEventListener('change',e=>{const f=e.target.files&&e.target.files[0];e.target.value='';if(f)call(()=>TC.importMidi(f))});
$('#fFolder').addEventListener('change',e=>{const f=Array.from(e.target.files||[]);e.target.value='';if(f.length){U.bt='lib';U.br=true;sync();call(()=>TC.scanFolder(f));renderBrowser()}});

/* zoom */
function zoomBy(k,anchorX){const tl=$('#tl'),ax=anchorX==null?tl.clientWidth/2:anchorX,b=(tl.scrollLeft+ax)/U.ppb;
 U.zoom=clamp(U.zoom*k,.25,Math.max(16,100/fitPpb()));arrange();renderTools();tl.scrollLeft=Math.max(0,b*U.ppb-ax)}
$('#tl').addEventListener('wheel',e=>{if(!(e.ctrlKey||e.metaKey))return;e.preventDefault();zoomBy(e.deltaY<0?1.25:1/1.25,e.clientX-$('#tl').getBoundingClientRect().left)},{passive:false});

/* ruler: seek, Shift+drag range, markers */
const rul=$('#rul');rul.addEventListener('pointerdown',e=>{if(e.button||e.target.closest('[data-mk]'))return;rul.setPointerCapture(e.pointerId);
 if(e.shiftKey&&has('setRange')){const a=snapB(beatAt(e.clientX),e),rn=$('#rng');let b=a;U.drag={range:true};
  const show=()=>{rn.classList.remove('hide');rn.style.left=f1(Math.min(a,b)*U.ppb)+'px';rn.style.width=f1(Math.abs(b-a)*U.ppb)+'px'};show();
  const mv=ev=>{b=snapB(beatAt(ev.clientX),ev);show()};
  rul.addEventListener('pointermove',mv);rul.addEventListener('pointerup',()=>{rul.removeEventListener('pointermove',mv);U.drag=null;if(Math.abs(b-a)>=1/16)call(()=>TC.setRange(Math.min(a,b),Math.max(a,b)));else render()},{once:true});return}
 call(()=>TC.seek(beatAt(e.clientX)));const mv=ev=>call(()=>TC.seek(beatAt(ev.clientX)));rul.addEventListener('pointermove',mv);rul.addEventListener('pointerup',()=>rul.removeEventListener('pointermove',mv),{once:true})});

/* clip drag: move (across lanes), trim start, repeats / trim length, fades — committed on release */
$('#lanes').addEventListener('pointerdown',e=>{const clip=e.target.closest('[data-cid]');if(!clip||e.button)return;const sc=findClip(clip.dataset.cid);if(!sc)return;e.preventDefault();
 const {t,c}=sc,h=(e.target.closest('[data-h]')||{}).dataset,mode=h&&h.h||'move',ppb=U.ppb,dur=Math.max(.0625,+c.duration||+c.length||1),reps=clamp(c.repeats|0||1,1,64),st0=+c.start||0,off0=+c.offset||0,L=+c.length||dur;
 const trimLen=mode==='rep'&&e.shiftKey,x0=e.clientX,y0=e.clientY,lane0=clip.parentElement,rowH=lane0.offsetHeight;let moved=false,patchV=null,dest=t.id;
 U.drag={cid:c.id};clip.setPointerCapture(e.pointerId);
 const mv=ev=>{const dx=ev.clientX-x0,dy=ev.clientY-y0;if(!moved&&Math.abs(dx)<4&&Math.abs(dy)<4)return;moved=true;const db=dx/ppb;
  if(mode==='move'){const st=Math.max(0,snapB(st0+db,ev));clip.style.left=f1(st*ppb)+'px';
   const li=$$('#lanes .lane'),lane=li.find(x=>{const r=x.getBoundingClientRect();return ev.clientY>=r.top&&ev.clientY<r.bottom});
   if(lane&&has('moveClip'))dest=lane.dataset.tid;
   const k=li.indexOf(li.find(x=>x.dataset.tid===dest))-li.indexOf(lane0);clip.style.transform=`translateY(${k*rowH}px)`;patchV={start:st}}
  else if(mode==='rep'&&!trimLen){const r=clamp(Math.round((reps*dur*ppb+dx)/(dur*ppb)),1,64);clip.style.width=f1(r*dur*ppb)+'px';patchV={repeats:r}}
  else if(mode==='rep'){const d=clamp(snapB(dur+db,ev),.0625,c.stretch?1e4:Math.max(.0625,L-off0));clip.style.width=f1(d*reps*ppb)+'px';patchV={duration:d}}
  else if(mode==='trim'){const d=clamp(snapB(st0+db,ev)-st0,Math.max(-st0,c.stretch?-1e4:-off0),dur-.0625);clip.style.left=f1((st0+d)*ppb)+'px';clip.style.width=f1((dur-d)*reps*ppb)+'px';patchV={start:nb(st0+d,4),offset:nb(Math.max(0,off0+d),4),duration:nb(dur-d,4)}}
  else{const tot=dur*reps,k=mode==='fi'?'fadeIn':'fadeOut',v0=+c[k]||0,v=clamp(snapB(v0+(mode==='fi'?db:-db),ev),0,tot);clip.style.setProperty(mode==='fi'?'--fi':'--fo',f1(v*ppb)+'px');patchV={[k]:v}}};
 const up=()=>{clip.removeEventListener('pointermove',mv);U.drag=null;
  if(moved&&patchV){if(mode==='move'&&dest!==t.id)call(()=>TC.moveClip(c.id,dest,patchV.start));else call(()=>TC.editClip(c.id,patchV))}
  else if(!moved){if(U.panel!=='clip')U.panel='clip';if(S().clipId!==c.id)call(()=>TC.selectClip(c.id));else renderPanel()}
  if(moved||U.pending)render()};
 clip.addEventListener('pointermove',mv);clip.addEventListener('pointerup',up,{once:true});clip.addEventListener('pointercancel',()=>{clip.removeEventListener('pointermove',mv);U.drag=null;render()},{once:true})});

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

/* file drag & drop: onto a lane adds a clip to that track, elsewhere creates new tracks */
const tl=$('#tl');const hasFiles=e=>e.dataTransfer&&Array.from(e.dataTransfer.types||[]).includes('Files');
let dragDepth=0,dropLane=null;const setDropLane=l=>{if(dropLane===l)return;if(dropLane)dropLane.classList.remove('drop');dropLane=l;if(l)l.classList.add('drop')};
tl.addEventListener('dragenter',e=>{if(hasFiles(e)){dragDepth++;tl.classList.add('over')}});
tl.addEventListener('dragleave',()=>{if(--dragDepth<=0){dragDepth=0;tl.classList.remove('over');setDropLane(null)}});
window.addEventListener('dragover',e=>{if(hasFiles(e)){e.preventDefault();e.dataTransfer.dropEffect='copy';setDropLane(e.target.closest&&e.target.closest('#lanes .lane'))}});
window.addEventListener('drop',e=>{if(!hasFiles(e))return;e.preventDefault();dragDepth=0;tl.classList.remove('over');const lane=dropLane;setDropLane(null);const files=Array.from(e.dataTransfer.files||[]);if(!files.length)return;
 const proj=files.find(f=>/\.trackcraft$/i.test(f.name));if(proj)return call(()=>TC.open(proj));
 const mid=files.find(f=>/\.midi?$/i.test(f.name));if(mid&&has('importMidi'))return call(()=>TC.importMidi(mid));
 const inTl=e.target.closest&&e.target.closest('#tl'),beat=inTl?snapB(beatAt(e.clientX),e):Math.round(TC.position()||0);
 call(()=>lane?TC.importFiles(files,beat,lane.dataset.tid):TC.importFiles(files,beat))});

/* scroll sync between timeline and header columns */
function syncScroll(){const y=tl.scrollTop;$('#tracks').scrollTop=y;$('#slots').scrollTop=y}
tl.addEventListener('scroll',syncScroll);
['#tracks','#slots'].forEach(s=>$(s).addEventListener('wheel',e=>{tl.scrollTop+=e.deltaY;e.preventDefault()},{passive:false}));
let rq=0;window.addEventListener('resize',()=>{cancelAnimationFrame(rq);rq=requestAnimationFrame(()=>{if(!U.drag)arrange()})});
window.addEventListener('blur',closeMenu);

/* static icons */
$$('i[data-i]').forEach(e=>e.outerHTML=ic(e.dataset.i));
$$('.fb[data-i]').forEach(b=>b.innerHTML=ic(b.dataset.i,13)+'<span class="lbl">'+esc(b.textContent.trim())+'</span>');
$$('#tracks,#slots').forEach(el=>el.style.paddingBottom='24px');$('#lanes').style.paddingBottom='24px';
if(!has('importMidi')&&!has('exportMidi')&&!has('scanFolder')&&!has('deviceList'))$('#btnMore').classList.add('hide');

TC.subscribe(kind=>{if(kind==='render')render();else if(kind==='value')patch();else if(kind==='transport'){transport();patch()}else if(kind==='status'){status();if(U.bt==='lib'||TC.previewId!==U.pv){U.pv=TC.previewId;renderBrowser()}}else render()});
render();requestAnimationFrame(frame);
})();
