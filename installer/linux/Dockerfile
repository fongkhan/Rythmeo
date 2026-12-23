# Tout ce qu'il faut pour construire et essayer Rythmeo pour Linux, sans rien installer sur la machine.
# Ubuntu 22.04 : la plus ancienne prise en charge, pour que le paquet marche aussi sur les suivantes et sur Debian 12.
FROM ubuntu:22.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl pkg-config python3 git file \
      libasound2-dev libdbus-1-dev libxkbcommon-dev libwayland-dev \
      ffmpeg hunspell hunspell-fr zenity xvfb xauth dbus-x11 desktop-file-utils appstream lintian \
      libgl1-mesa-dri libegl1 libgles2 mesa-vulkan-drivers libxkbcommon-x11-0 libxcursor1 libxi6 libxrandr2 libx11-xcb1 imagemagick x11-apps xdotool \
 && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -fsSL -o /tmp/rustup.sh https://sh.rustup.rs && sh /tmp/rustup.sh -y --profile minimal && rm /tmp/rustup.sh && cargo --version
