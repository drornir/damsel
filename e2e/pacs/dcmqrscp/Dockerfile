FROM debian:trixie-20261218-slim

# Install from the snapshot that the base image was made from. The normal mirror
# drops a package version as soon as there is a newer one.
RUN sed -i -e '/^URIs:/d' -e 's/^# http/URIs: http/' /etc/apt/sources.list.d/debian.sources \
    && apt-get -o Acquire::Check-Valid-Until=false update \
    && apt-get install -y --no-install-recommends dcmtk=3.6.9-5+deb13u3 \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o dcmtk -g dcmtk /var/lib/dcmtk/db

USER dcmtk
CMD ["dcmqrscp"]
