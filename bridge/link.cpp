// SPDX-License-Identifier: GPL-3.0-or-later
// Read-only Link peer. Never commit tempo or transport changes.
#include <ableton/Link.hpp>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <thread>
int main(int argc, char** argv) {
  const bool dry = argc == 2 && std::strcmp(argv[1],"--self-test")==0;
  if (!dry && (argc!=2 || std::strcmp(argv[1],"--listen"))) {
    std::fprintf(stderr,"Choose --self-test (offline) or --listen (connect to LAN Link peers)\n");
    return 2;
  }
  using namespace std::chrono;
  ableton::Link link(124.0);
  if(!dry) link.enable(true);
  do {
    const auto snap = link.captureAppSessionState();
    const auto now = link.clock().micros();
    const auto stamp = duration_cast<milliseconds>(system_clock::now().time_since_epoch()).count();
    const double tempo = snap.tempo(), phase = snap.phaseAtTime(now,4.);
    if(dry && (std::abs(tempo-124.)>.001 || phase<0 || phase>=4)) return 1;
    if(dry || link.numPeers()) {
      std::printf("{\"at\":%lld,\"bpm\":%.5f,\"phase\":%.6f,\"source\":\"Link\",\"quantum\":4}\n",
        static_cast<long long>(stamp),tempo,phase);
      std::fflush(stdout);
    }
    if(!dry) std::this_thread::sleep_for(milliseconds(40));
  } while(!dry);
}
