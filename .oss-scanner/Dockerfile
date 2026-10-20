FROM kalilinux/kali-rolling@sha256:4be87f78671419c13dcf4f207ead1cfc0de178ea281b3f69c0f49b69ba4e79b1

ENV \
    CARGO_BUILD_JOBS=2 \
    CARGO_HOME=/opt/cargo \
    CARGO_TERM_COLOR=never \
    CC=clang \
    CFLAGS="--debug -fno-omit-frame-pointer" \
    CXX=clang++ \
    CXXFLAGS="--debug -fno-omit-frame-pointer" \
    DEBIAN_FRONTEND=noninteractive \
    RUSTFLAGS="--codegen force-frame-pointers=yes" \
    RUSTUP_HOME=/opt/rustup \
    RUST_BACKTRACE=1

ENV PATH="/opt/cargo/bin:/src/target/debug:${PATH}"

RUN apt-get update && apt-get install --assume-yes --no-install-recommends \
      bash \
      build-essential \
      ca-certificates \
      clang \
      coreutils \
      curl \
      git \
      jq \
      libssl-dev \
      kali-tools-database \
      kali-tools-exploitation \
      kali-tools-forensics \
      kali-tools-fuzzing \
      kali-tools-passwords \
      kali-tools-reverse-engineering \
      kali-tools-sniffing-spoofing \
      kali-tools-vulnerability \
      kali-tools-web \
      openssh-client \
      pkg-config \
      python3 \
    && rm --force --recursive /var/lib/apt/lists/*

COPY --exclude=target \
     --exclude=crates/**/target \
     --exclude=.pre-commit-config.yaml \
     --exclude=.jj \
     . /src

WORKDIR /src

RUN curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location \
      https://sh.rustup.rs \
    | bash /dev/stdin --yes --no-modify-path --default-toolchain none \
    && rustup toolchain install \
    && rustup show \
    && cargo --version \
    && rustc --version

RUN WEBSITE=/opt/radicle.dev \
    && git clone --filter=blob:none --sparse --no-checkout \
      https://seed.radicle.dev/z371PVmDHdjJucejRoRYJcDEvD5pp.git \
      /opt/radicle.dev \
    && git -C $WEBSITE sparse-checkout set --no-cone _guides \
    && git -C $WEBSITE reset --hard HEAD \
    && rm --force --recursive $WEBSITE/.git \
    && mv $WEBSITE/_guides $WEBSITE/guides

RUN cargo fetch --locked
ENV CARGO_NET_OFFLINE=true

RUN cargo build --frozen --workspace --all-features --lib --bins --examples

RUN cargo test \
    --frozen \
    --lib \
    --all-features \
    --package radicle \
    --package radicle-crypto \
    --package radicle-node \
    --package radicle-protocol

CMD ["bash"]
