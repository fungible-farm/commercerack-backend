# syntax=docker/dockerfile:1.7
# CommerceRack legacy Perl backend (PSGI under uWSGI) -> container. Interim until the Rust port lands.
# build: just build    run: just up
FROM debian:trixie-slim AS base

ARG CPAN_FEATURES=""
ENV DEBIAN_FRONTEND=noninteractive \
    PERL5LIB=/backend/lib \
    LANG=C.UTF-8

# Optional build secret `ca_bundle`: extra CA for TLS-intercepting proxies (no-op when empty).
# When present, apt is switched to https (proxy-only egress) and cpanm/curl trust it.
# Debian-packaged Perl modules first (prebuilt XS, fewer cpanm failures); cpanfile covers the rest.
RUN --mount=type=secret,id=ca_bundle,required=false \
    set -eux; \
    CA=/run/secrets/ca_bundle; \
    if [ -s "$CA" ]; then \
      sed -i 's|http://|https://|g' /etc/apt/sources.list.d/debian.sources; \
      echo "Acquire::https::CAInfo \"$CA\";" > /etc/apt/apt.conf.d/99ca; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
      ca-certificates curl gettext-base make gcc libc6-dev \
      perl cpanminus libpq-dev libmemcached-dev libssl-dev libxml2-dev libexpat1-dev \
      uwsgi-core uwsgi-plugin-psgi \
      libdbi-perl libdbd-pg-perl libplack-perl libcgi-pm-perl libcgi-psgi-perl \
      libjson-perl libjson-xs-perl libyaml-perl libyaml-syck-perl libtry-tiny-perl libclone-perl \
      libfile-slurp-perl libfile-copy-recursive-perl libdata-guid-perl libdata-uuid-perl \
      libtext-csv-perl libtext-csv-xs-perl liburi-perl libwww-perl libhttp-cookies-perl \
      libio-socket-ssl-perl libio-string-perl libio-stringy-perl libnet-dns-perl \
      libmime-lite-perl libmime-types-perl libmime-tools-perl libmail-dkim-perl \
      libcrypt-cbc-perl libcrypt-openssl-rsa-perl libdigest-hmac-perl libdigest-sha-perl \
      libarchive-zip-perl libcdb-file-perl libdate-calc-perl libdate-manip-perl libtimedate-perl \
      libdatetime-perl libdatetime-timezone-perl libhtml-parser-perl libhtml-tree-perl \
      libcss-tiny-perl libjavascript-minifier-perl libmojolicious-perl \
      libxml-libxml-perl libxml-libxslt-perl libxml-parser-perl libxml-sax-perl libxml-simple-perl \
      libxml-writer-perl libxml-rss-perl libxml-feed-perl libsoap-lite-perl \
      libimage-magick-perl libgd-barcode-perl libredis-perl libanyevent-perl libanyevent-http-perl \
      libcache-memcached-perl; \
    rm -f /etc/apt/apt.conf.d/99ca; \
    rm -rf /var/lib/apt/lists/*

WORKDIR /backend
COPY cpanfile ./
# GUESS: --notest; legacy dists' test suites are largely network/env bound.
RUN --mount=type=secret,id=ca_bundle,required=false \
    set -eux; \
    CA=/run/secrets/ca_bundle; \
    if [ -s "$CA" ]; then export SSL_CERT_FILE=$CA PERL_LWP_SSL_CA_FILE=$CA CURL_CA_BUNDLE=$CA; fi; \
    cpanm --notest --quiet --installdeps . ${CPAN_FEATURES:+--with-feature=$CPAN_FEATURES}; \
    rm -rf /root/.cpanm

COPY . /backend
# legacy absolute paths: /httpd == /backend, modules -> lib (symlink already in repo)
RUN ln -sfn /backend /httpd \
 && chmod +x /backend/docker/entrypoint.sh

# smoke: core modules compile (fails the build early instead of at first request)
RUN perl -c lib/DBINFO/DSN.pm && perl -MDBD::Pg -MPlack::Request -e1

EXPOSE 9000
ENTRYPOINT ["/backend/docker/entrypoint.sh"]
# GUESS: jsonapi.pl is the primary app; other vassals (media, vstore, webapi, spooler) not wired yet.
# uWSGI http mode replaces the legacy nginx->unix-socket hop for dev.
CMD ["uwsgi", "--plugin", "psgi", "--http-socket", ":9000", "--psgi", "/backend/uwsgi/jsonapi.pl", \
     "--master", "--processes", "4", "--die-on-term", "--spooler-external", "/dev/shm/spooler"]
HEALTHCHECK --interval=15s --timeout=3s --start-period=30s CMD curl -fsS -o /dev/null http://127.0.0.1:9000/ || exit 1
