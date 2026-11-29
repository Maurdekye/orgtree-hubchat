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
| FFmpeg libraries used by it (since 1.4.6) | libavcodec58, libavformat58, libavutil56, libswresample3, libavfilter7 and their codec libraries | as built by Ubuntu: GPL-2+ (Ubuntu enables GPL components) |

Each release's exact package versions are printed by the "AppImage media
(Ubuntu host)" step of that release's Linux build log. The corresponding
source code is Ubuntu's source package of each listed version (for example
`apt-get source gstreamer1.0-libav=<version>` on Ubuntu 22.04, or
https://launchpad.net/ubuntu/+source/<package>). If you can't get it there,
ask through the project's issue tracker and it will be provided for at least
three years after the release.

The FFmpeg decoders cover patented formats such as H.264 and AAC. Whether you
may use them can depend on where you are.

This file ships inside the AppImage as
`usr/share/doc/hubchat/APPIMAGE-THIRD-PARTY.md`.
