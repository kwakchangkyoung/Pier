FROM alpine:3.21
RUN apk add --no-cache pure-ftpd \
    && adduser -D -h /home/pier pier \
    && echo 'pier:pierpass' | chpasswd \
    && mkdir -p /home/pier \
    && chown pier:pier /home/pier
EXPOSE 21 30000-30009
# 로컬 테스트 전용이다. unix 인증, chroot, 패시브 포트 30000-30009.
CMD ["pure-ftpd", "-l", "unix", "-E", "-j", "-R", "-P", "127.0.0.1", "-p", "30000:30009"]
