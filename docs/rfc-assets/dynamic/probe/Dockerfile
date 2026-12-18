FROM debian:trixie
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
  build-essential ninja-build meson python3 python3-venv python3-tomli libglib2.0-dev pkg-config flex bison \
  xz-utils wget ca-certificates file binutils-multiarch \
  gcc-x86-64-linux-gnu gcc-i686-linux-gnu gcc-arm-linux-gnueabihf libc6-dev-amd64-cross libc6-dev-i386-cross libc6-dev-armhf-cross \
  gdb-multiarch lldb qemu-user elfutils libcapstone-dev && rm -rf /var/lib/apt/lists/*
RUN wget -q https://download.qemu.org/qemu-11.1.4.tar.xz && tar xf qemu-11.1.4.tar.xz && cd qemu-11.1.4 && \
  ./configure --prefix=/opt/qemu --target-list=x86_64-linux-user,i386-linux-user,aarch64-linux-user,arm-linux-user --enable-plugins --enable-capstone --disable-docs && \
  make -j8 && make install && make -j8 contrib-plugins || true
