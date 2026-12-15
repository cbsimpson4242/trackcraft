// SPDX-License-Identifier: GPL-3.0-or-later
// Arrange the built-in source loops into a 96-bar demo, with a separate
// MIDI part, a drum pattern and evolving gain. Use public editor actions.
(async()=>{
  const tc=window.TC;
  window.confirm=()=>true;
  tc.demo();
  const track=i=>tc.state.tracks[i];
  function place(i,segments){
    const t=track(i);
    tc.select(t.id);
    for(const [index,[bar,bars,pitch=0]] of segments.entries()){
      if(index)tc.duplicateClip();
      tc.editClip(tc.state.clipId,{start:bar*4,repeats:Math.round(bars*4/t.length),pitch});
    }
  }
  place(0,[[0,40],[48,32],[84,12]]);
  place(1,[[8,16],[24,16,-5],[48,16],[64,16,-5],[84,8]]);
  place(2,[[16,8],[24,16,-5],[48,16],[64,16,-5]]);
  place(3,[[4,32],[36,4],[44,36],[80,12]]);
  place(4,[[8,8],[20,20],[46,18],[66,14],[84,8]]);
  place(5,[[8,32],[48,32],[84,4]]);
  place(6,[[0,24],[24,16,-5],[40,24],[64,16,-5],[80,16]]);
  place(7,[[16,8],[32,8,-5],[44,12],[60,4],[64,16,-5],[84,4]]);
  tc.update(track(6).id,{send:.16});
  tc.update(track(7).id,{send:.24});
  tc.setAuto(track(6).id,[{beat:0,value:.15},{beat:32,value:1},{beat:160,value:.85},{beat:172,value:.35},{beat:192,value:1},{beat:356,value:.7},{beat:384,value:0}]);
  tc.setAuto(track(7).id,[{beat:64,value:.2},{beat:78,value:.87},{beat:155,value:.9},{beat:172,value:.18},{beat:192,value:1},{beat:315,value:.95},{beat:350,value:.18}]);
  tc.addInstrument('drums');
  tc.instrument(track(8).id,{beats:8,swing:.19,notes:Array.from({length:16},(_,i)=>({beat:i*.5+.25,note:i%8===7?38:42,velocity:i%8===7?.34:.12,duration:.08}))});
  place(8,[[12,28],[46,34],[84,4]]);
  tc.addInstrument('pad');
  const notes=[];
  for(const [index,root] of [53,49,56,51].entries()){
    for(const interval of [0,index===0?3:4,7])notes.push({beat:index*4,note:root+interval,duration:3.93,velocity:.23});
  }
  tc.instrument(track(9).id,{beats:16,notes});
  tc.update(track(9).id,{send:.42,volume:.5});
  place(9,[[0,12],[36,4,-5],[40,12],[76,4,-5],[80,16]]);
  tc.setAuto(track(9).id,[{beat:0,value:.08},{beat:28,value:.73},{beat:160,value:.95},{beat:196,value:.5},{beat:340,value:.6},{beat:384,value:0}]);
  tc.setMaster(.73);
  for(const [bar,name] of [[0,'Boarding'],[8,'Groove'],[16,'Lift'],[24,'First crossing'],[40,'Break'],[48,'Return'],[64,'Second crossing'],[80,'Last call'],[84,'Outro']]){
    tc.seek(bar*4);tc.mark(name);
  }
  tc.stop();tc.save();await tc.exportWav({normalize:true,bits:24});
  return [tc.state.beats,tc.state.tracks.length,tc.state.message];
})()
