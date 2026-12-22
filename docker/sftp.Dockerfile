FROM atmoz/sftp:latest
# named volume이 붙기 전 이미지 안에 소유자가 맞춰진 디렉터리를 만들어
# Docker가 volume 초기 소유권을 그대로 복사하게 한다.
RUN mkdir -p /home/pier/upload && chown -R 1001:1001 /home/pier/upload
