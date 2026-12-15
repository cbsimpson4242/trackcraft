// SPDX-License-Identifier: GPL-3.0-or-later
// Single-use child process for trusted, stereo CLAP effects. Audio uses
// private files so that plugin console output cannot contaminate the signal.
#include <clap/clap.h>
#include <atomic>
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <dlfcn.h>
#include <stdexcept>
#include <string>
#include <unistd.h>

namespace {
constexpr uint32_t block=512;
std::atomic<bool> callback{false},restart{false};
// Query the final latency immediately after activation.
const clap_host_latency_t latency{[](const clap_host_t*){}};
const clap_host_log_t logger{[](const clap_host_t*,clap_log_severity severity,const char* message){
    if(severity>=CLAP_LOG_WARNING&&message)fprintf(stderr,"CLAP: %s\n",message);
}};
const clap_host_t host{
    CLAP_VERSION, nullptr, "TrackCraft", "TrackCraft contributors", "", "0.2",
    [](auto*, const char* id) -> const void* {
        if(!strcmp(id,CLAP_EXT_LATENCY))return &latency;
        if(!strcmp(id,CLAP_EXT_LOG))return &logger;
        return nullptr;
    },
    [](auto*){restart=true;}, [](auto*){}, [](auto*){callback=true;}
};
struct Instance {
    void* lib=nullptr;
    const clap_plugin_entry_t* entry=nullptr;
    const clap_plugin_t* fx=nullptr;
    uint32_t aux=0, delayFrames=0;
    bool active=false, running=false;
    ~Instance(){
        if(running)fx->stop_processing(fx);
        if(active)fx->deactivate(fx);
        if(fx)fx->destroy(fx);
        if(entry)entry->deinit();
        if(lib)dlclose(lib);
    }
    void load(const char* path,const char* id){
        lib=dlopen(path,RTLD_NOW|RTLD_LOCAL);
        if(!lib)throw std::runtime_error(dlerror());
        auto e=(const clap_plugin_entry_t*)dlsym(lib,"clap_entry");
        if(!e||!clap_version_is_compatible(e->clap_version)||!e->init(path))throw std::runtime_error("CLAP initialization failed");
        entry=e;
        auto factory=(const clap_plugin_factory_t*)e->get_factory(CLAP_PLUGIN_FACTORY_ID);
        if(!factory||!(fx=factory->create_plugin(factory,&host,id))||!fx->init(fx))throw std::runtime_error("Cannot create that CLAP ID");
        auto ports=(const clap_plugin_audio_ports_t*)fx->get_extension(fx,CLAP_EXT_AUDIO_PORTS);
        for(bool input:{true,false}){
            clap_audio_port_info_t port{};
            const auto count=ports?ports->count(fx,input):0;
            if(!count||count>(input?2u:1u)||!ports->get(fx,0,input,&port)||port.channel_count!=2)
                throw std::runtime_error("Choose an effect with one stereo input and one stereo output");
            if(count==2){
                if(!ports->get(fx,1,true,&port)||port.channel_count<1||port.channel_count>2)
                    throw std::runtime_error("Unsupported sidechain layout");
                aux=port.channel_count;
            }
        }
        auto mode=(const clap_plugin_render_t*)fx->get_extension(fx,CLAP_EXT_RENDER);
        if(mode&&(mode->has_hard_realtime_requirement(fx)||!mode->set(fx,CLAP_RENDER_OFFLINE)))
            throw std::runtime_error("Offline mode unavailable");
        activate();
    }
    void activate(){
        restart=false;
        active=fx->activate(fx,48000,1,block);
        if(!active)throw std::runtime_error("Activation failed");
        auto delay=(const clap_plugin_latency_t*)fx->get_extension(fx,CLAP_EXT_LATENCY);
        if(delay)delayFrames=delay->get(fx);
        if(delayFrames>480000)throw std::runtime_error("Plugin latency exceeds ten seconds");
        running=fx->start_processing(fx);
        if(!running)throw std::runtime_error("Start failed");
    }
    void render(FILE* src,FILE* dst,unsigned retry=0){
        clap_input_events_t events{nullptr,[](const clap_input_events_t*)->uint32_t{return 0;},
           [](const clap_input_events_t*,uint32_t)->const clap_event_header_t*{return nullptr;}};
        clap_output_events_t discard{nullptr,[](const clap_output_events_t*,const clap_event_header_t*){return false;}};
        float a[block],b[block],c[block],d[block],pcm[block*2];
        float silence[block]{};float* side[]={silence,silence};
        float* in[]={a,b};float* out[]={c,d};
        clap_event_transport_t clock{};
        clock.header={sizeof(clock),0,CLAP_CORE_EVENT_SPACE_ID,CLAP_EVENT_TRANSPORT,0};
        clock.flags=CLAP_TRANSPORT_HAS_TEMPO|CLAP_TRANSPORT_HAS_TIME_SIGNATURE|CLAP_TRANSPORT_IS_PLAYING|CLAP_TRANSPORT_HAS_SECONDS_TIMELINE;
        clock.tempo=120;clock.tsig_num=clock.tsig_denom=4;
        int64_t frame=0;
        // Trim leading latency and feed silence for the delayed final samples.
        size_t pad=delayFrames, skip=delayFrames;
        for(;;){
            auto n=fread(pcm,2*sizeof(float),block,src);
            if(!n){
                if(!pad||!frame)break;
                n=std::min<size_t>(block,pad);
                std::fill_n(pcm,2*n,0.0f);
                pad-=n;
            }
            for(size_t i=0;i<n;i++){a[i]=pcm[2*i];b[i]=pcm[2*i+1];c[i]=d[i]=0;}
            if(callback.exchange(false))fx->on_main_thread(fx);
            if(restart){
                if(retry>=2)throw std::runtime_error("Plugin requested repeated restarts");
                fx->stop_processing(fx);running=false;
                fx->deactivate(fx);active=false;
                if(fflush(dst)||ftruncate(fileno(dst),0)||fseek(dst,0,SEEK_SET)||fseek(src,0,SEEK_SET))
                    throw std::runtime_error("Failed to reset the offline buffers");
                activate();
                return render(src,dst,retry+1);
            }
            clock.song_pos_seconds=static_cast<clap_sectime>(frame*(double)CLAP_SECTIME_FACTOR/48000);
            clap_audio_buffer_t inputs[]={{in,nullptr,2,0,0},{side,nullptr,aux,0,3}},output{out,nullptr,2,0,0};
            clap_process_t process{frame,(uint32_t)n,&clock,inputs,&output,aux?2u:1u,1,&events,&discard};
            if(fx->process(fx,&process)==CLAP_PROCESS_ERROR)throw std::runtime_error("CLAP processing failed");
            for(size_t i=0;i<n;i++){
                if(!std::isfinite(c[i])||!std::isfinite(d[i]))throw std::runtime_error("Nonfinite plugin output");
                pcm[2*i]=c[i];pcm[2*i+1]=d[i];
            }
            const auto trim=std::min(n,skip);
            skip-=trim;
            if(fwrite(pcm+trim*2,2*sizeof(float),n-trim,dst)!=n-trim)throw std::runtime_error("Output write failed");
            frame+=n;
        }
        if(!frame||ferror(src)||fflush(dst))throw std::runtime_error("Empty input or I/O error");
    }
};
}
int main(int argc,char** argv){
    if(argc!=5)return 2;
    try {
        Instance plugin;
        plugin.load(argv[1],argv[2]);
        FILE* src=fopen(argv[3],"rb");
        FILE* dst=fopen(argv[4],"wbx");
        if(!src||!dst)throw std::runtime_error("Could not open staging files");
        plugin.render(src,dst);
        fclose(src);
        if(fclose(dst))throw std::runtime_error("Could not finalize PCM");
    } catch(const std::exception& e){fprintf(stderr,"%s\n",e.what());return 1;}
}
