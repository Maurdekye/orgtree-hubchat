# Third-party components in Hubchat's Linux AppImage

Hubchat itself is MIT-licensed (`LICENSE`). Its Linux AppImage also carries
shared libraries and plugins taken unmodified from the Ubuntu 22.04 packages
of the build machine (`.github/workflows/build-linux.yml`), so that it runs
on any distribution. They keep their own licences:

| Component | Ubuntu 22.04 packages | Licence |
| --- | --- | --- |
| WebKitGTK, GTK and their libraries | libwebkit2gtk-4.1-0, libgtk-3-0 and dependencies | LGPL-2.1+ and others, per package |
| GStreamer core and plugins (since 1.4.6) | libgstreamer1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-gl | LGPL-2.1+ |
| GStreamer FFmpeg plugin (since 1.4.6) | gstreamer1.0-libav | LGPL-2.1+ |
| FFmpeg libraries used by it (since 1.4.6) | libavcodec58, libavformat58, libavutil56, libavfilter7, libswresample3, libswscale5, libpostproc55 and their codec libraries | as built by Ubuntu: GPL-2+ (Ubuntu enables GPL components) |

Exact versions bundled in Hubchat 1.4.6 (amd64 and arm64 alike, measured in
the 1.4.6 Linux build):

| Ubuntu 22.04 package | Version | Ubuntu source package |
| --- | --- | --- |
| libgstreamer1.0-0 | 1.20.3-0ubuntu1.2 | gstreamer1.0 |
| gstreamer1.0-plugins-base | 1.20.1-1ubuntu0.9 | gst-plugins-base1.0 |
| gstreamer1.0-gl | 1.20.1-1ubuntu0.9 | gst-plugins-base1.0 |
| gstreamer1.0-plugins-good | 1.20.3-0ubuntu1.11 | gst-plugins-good1.0 |
| gstreamer1.0-libav | 1.20.3-0ubuntu1 | gst-libav1.0 |
| libavcodec58, libavformat58, libavutil56, libavfilter7, libswresample3, libswscale5, libpostproc55 | 7:4.4.2-0ubuntu0.22.04.1 | ffmpeg |

Later releases may pick up newer Ubuntu security updates; each release's
exact versions are printed by the "AppImage media (Ubuntu host)" step of its
Linux build log, and this table is updated with them. The corresponding
source code is Ubuntu's source package of each listed version (for example
`apt-get source gstreamer1.0-libav=<version>` on Ubuntu 22.04, or
https://launchpad.net/ubuntu/+source/<package>). If you can't get it there,
ask through the project's issue tracker and it will be provided for at least
three years after the release.

The FFmpeg decoders cover patented formats such as H.264 and AAC. Whether you
may use them can depend on where you are.

This file ships inside the AppImage as
`usr/share/doc/hubchat/APPIMAGE-THIRD-PARTY.md`.
