# Builds the Linux packages (.deb and AppImage) of My Mailbox.
# Ubuntu 22.04, so the result also runs on newer Ubuntu releases (24.04 and later).
FROM ubuntu:22.04

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl wget file xz-utils pkg-config patchelf \
      libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev \
      libssl-dev libdbus-1-dev \
    && rm -rf /var/lib/apt/lists/*

# Node.js (for the Tauri command line) and Rust
ARG NODE_VERSION=22.12.0
RUN curl -fsSL https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-linux-x64.tar.xz \
      | tar -xJ -C /usr/local --strip-components=1
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH=/root/.cargo/bin:$PATH
# The AppImage tools are themselves AppImages; there is no FUSE inside a container.
ENV APPIMAGE_EXTRACT_AND_RUN=1

WORKDIR /build
COPY linux/build.sh /usr/local/bin/build-my-mailbox
RUN chmod +x /usr/local/bin/build-my-mailbox
CMD ["build-my-mailbox"]
