# Backup and restore image (rust-core/T14). Build from the repository root.
FROM postgres:18.6-alpine@sha256:9ba53c7d41ea093baf5c1ba635ba5434c4f979880527d49bb7d9237d3193085b
RUN apk add --no-cache age curl
COPY deploy/docker/backup/backup.sh deploy/docker/backup/restore.sh /usr/local/bin/
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/backup.sh"]
