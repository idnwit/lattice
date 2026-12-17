# Images for the compose development environment
# (docs/architecture/17-dev-compose.md). No image contains Lattice binaries:
# every service runs host-built binaries from the read-only `/target` mount
# (DC-5).

# DC-8, DC-9: any base whose glibc is at least the build host's glibc.
ARG BASE_IMAGE=ubuntu:24.04

FROM ${BASE_IMAGE} AS base
RUN export DEBIAN_FRONTEND=noninteractive \
    && apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY node-entry.sh /usr/local/bin/lattice-node-entry
VOLUME /var/lib/lattice

# DC-10: GPUI runtime libraries, Xvfb, and the CPU Vulkan driver.
FROM base AS deck
RUN export DEBIAN_FRONTEND=noninteractive \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        libfontconfig1 libxkbcommon0 libxkbcommon-x11-0 \
        xvfb libvulkan1 mesa-vulkan-drivers \
        xdotool xclip scrot \
        x11vnc novnc websockify \
    && rm -rf /var/lib/apt/lists/* \
    && ln -s "$(ls /usr/share/vulkan/icd.d/lvp_icd*.json | head -n 1)" /usr/local/share/lvp_icd.json
# DC-17: the Vulkan loader sees only the lavapipe ICD.
ENV VK_DRIVER_FILES=/usr/local/share/lvp_icd.json \
    VK_ICD_FILENAMES=/usr/local/share/lvp_icd.json \
    DISPLAY=:99
