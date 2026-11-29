#!/usr/bin/env bash
# Inline media in the Linux AppImage (docket hubchat-linux-appimage-inline-video-audio-doesn-t):
#   appimage-media.sh prepare <AppImage> <work>   on the build host (Ubuntu 22.04, the AppImage's
#                                                  own GStreamer version): extract it, copy the host's
#                                                  gst-inspect/gst-launch next to it (tests only, never
#                                                  into the AppImage) and make the synthetic clips
#   appimage-media.sh check <work> <label>         on any distro (the host itself, or a Fedora
#                                                  container): the bundled plugins are there, only they
#                                                  load, and H.264+AAC (.mp4) and VP9+Opus (.webm) decode
# The clips are synthetic, 2 s, with a SILENT audio track (anullsrc: zeros, no tone); they decode into
# fakesink, so nothing plays and no audio device is opened. Exit 0 = pass.
set -euo pipefail

need_plugins=(
  libgstcoreelements.so libgstplayback.so libgsttypefindfunctions.so libgstapp.so
  libgstaudioconvert.so libgstaudioresample.so libgstvideoconvert.so libgstvideoscale.so
  libgstisomp4.so libgstmatroska.so libgstvpx.so libgstopus.so libgstlibav.so libgstautodetect.so
)

case "${1:-}" in
prepare)
  app="$2"; work="$3"
  rm -rf "$work"; mkdir -p "$work/tools"
  app="$(readlink -f "$app")"
  ( cd "$work" && "$app" --appimage-extract >/dev/null )
  test -d "$work/squashfs-root" || { echo "FAIL: extraction"; exit 1; }
  for t in gst-inspect-1.0 gst-launch-1.0; do cp "$(command -v "$t")" "$work/tools/"; done
  # the host's GStreamer version, which the tools are built for
  gst-inspect-1.0 --version | sed -n 's/^GStreamer //p' > "$work/tools/host-gstreamer-version"
  ffmpeg -v error -y -f lavfi -i testsrc2=size=320x240:rate=25 -f lavfi -i anullsrc=r=48000:cl=stereo -t 2 \
    -c:v libx264 -profile:v main -pix_fmt yuv420p -c:a aac -shortest "$work/h264-aac.mp4"
  ffmpeg -v error -y -f lavfi -i testsrc2=size=320x240:rate=25 -f lavfi -i anullsrc=r=48000:cl=stereo -t 2 \
    -c:v libvpx-vp9 -b:v 200k -c:a libopus -shortest "$work/vp9-opus.webm"
  du -sh "$app" "$work/squashfs-root/usr/lib/gstreamer-1.0" 2>/dev/null || true
  echo "prepared $work"
  ;;
check)
  work="$(readlink -f "$2")"; label="$3"
  root="$work/squashfs-root"; fails=0
  ok() { echo "PASS $label: $*"; }
  bad() { echo "FAIL $label: $*"; fails=$((fails + 1)); }
  plugins="$root/usr/lib/gstreamer-1.0"
  scanner="$root/usr/lib/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner"
  if [ -d "$plugins" ]; then ok "bundled plugin folder usr/lib/gstreamer-1.0 ($(ls "$plugins" | wc -l) files, $(du -sh "$plugins" | cut -f1))"
  else bad "no bundled plugin folder usr/lib/gstreamer-1.0"; fi
  for p in "${need_plugins[@]}"; do [ -f "$plugins/$p" ] || bad "missing plugin $p"; done
  [ -x "$scanner" ] && ok "bundled gst-plugin-scanner" || bad "no bundled gst-plugin-scanner"
  hook="$root/apprun-hooks/linuxdeploy-plugin-gstreamer.sh"
  [ -f "$hook" ] && ok "AppRun GStreamer hook" || bad "no AppRun GStreamer hook"
  if [ "$fails" -gt 0 ]; then echo "RESULT $label: FAIL ($fails)"; exit 1; fi

  # exactly what Hubchat runs with inside the AppImage (linux_gstreamer.rs plan + the hook), the
  # registry in a scratch folder; the host's tools find the bundled libraries first
  reg="$work/registry-$label.bin"; rm -f "$reg"
  run() {
    env -u GST_PLUGIN_PATH -u GST_PLUGIN_SYSTEM_PATH \
      LD_LIBRARY_PATH="$root/usr/lib" \
      GST_PLUGIN_SYSTEM_PATH_1_0="$plugins" GST_PLUGIN_PATH_1_0="$plugins" \
      GST_PLUGIN_SCANNER_1_0="$scanner" GST_REGISTRY_REUSE_PLUGIN_SCANNER=no \
      GST_REGISTRY_1_0="$reg" "$@"
  }
  have="$(run "$work/tools/gst-inspect-1.0" --version | sed -n 's/^GStreamer //p')"
  echo "INFO $label: bundled GStreamer $have, tools built for $(cat "$work/tools/host-gstreamer-version"), system: $(command -v gst-inspect-1.0 >/dev/null && gst-inspect-1.0 --version | sed -n 's/^GStreamer //p' || echo none)"
  for el in avdec_h264 avdec_aac vp9dec opusdec qtdemux matroskademux playbin decodebin; do
    run "$work/tools/gst-inspect-1.0" "$el" >/dev/null 2>&1 && ok "element $el" || bad "element $el not found"
  done
  # only bundled plugins in the registry
  outside="$(strings "$reg" 2>/dev/null | grep -E '^/.*\.so$' | grep -v "^$plugins/" || true)"
  inside="$(strings "$reg" 2>/dev/null | grep -cE "^$plugins/.*\.so$" || true)"
  if [ -n "$outside" ]; then bad "plugins from outside the AppImage loaded: $(echo "$outside" | head -3 | tr '\n' ' ')"
  elif [ "${inside:-0}" -gt 0 ]; then ok "registry lists $inside bundled plugins, none from outside"
  else bad "registry lists no plugins"; fi
  # explicit decoders (qtdemux hands avdec_h264 its avc stream directly: h264parse is in plugins-bad,
  # which the AppImage doesn't bundle), then playbin as WebKit autoplugs
  run "$work/tools/gst-launch-1.0" -q filesrc location="$work/h264-aac.mp4" ! qtdemux name=d \
    d.video_0 ! queue ! avdec_h264 ! fakesink d.audio_0 ! queue ! aacparse ! avdec_aac ! fakesink \
    && ok "H.264 Main + AAC decoded (avdec_h264, avdec_aac)" || bad "H.264 + AAC decode"
  run "$work/tools/gst-launch-1.0" -q filesrc location="$work/vp9-opus.webm" ! matroskademux name=d \
    d.video_0 ! queue ! vp9dec ! fakesink d.audio_0 ! queue ! opusdec ! fakesink \
    && ok "VP9 + Opus decoded (vp9dec, opusdec)" || bad "VP9 + Opus decode"
  for clip in h264-aac.mp4 vp9-opus.webm; do
    run "$work/tools/gst-launch-1.0" -q playbin uri="file://$work/$clip" video-sink=fakesink audio-sink=fakesink \
      && ok "playbin plays $clip" || bad "playbin $clip"
  done
  if [ "$fails" -gt 0 ]; then echo "RESULT $label: FAIL ($fails)"; exit 1; fi
  echo "RESULT $label: PASS"
  ;;
*)
  echo "usage: $0 prepare <AppImage> <work> | check <work> <label>" >&2; exit 2 ;;
esac
