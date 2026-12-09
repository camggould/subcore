# Subcore Persistent Open-Source Agent Sandbox Image
# Compatible with Apple's open-source `container` microVM runtime and Docker/OrbStack.
# Gives Subcore a persistent isolated Linux workspace (/workspace -> ./data/sandbox)
# with multi-file projects, Python/Node packages, shaders, audio worklets, and zero host secrets.
FROM alpine:3.21

RUN apk add --no-cache \
    bash \
    coreutils \
    curl \
    python3 \
    py3-pip \
    nodejs \
    npm \
    git \
    jq \
    sqlite \
    bc \
    && adduser -D -u 1000 sandbox \
    && mkdir -p /workspace && chown sandbox:sandbox /workspace

USER sandbox
ENV HOME=/home/sandbox
ENV PIP_BREAK_SYSTEM_PACKAGES=1
ENV PATH="/home/sandbox/.local/bin:/workspace/node_modules/.bin:${PATH}"
WORKDIR /workspace
CMD ["sleep", "infinity"]
