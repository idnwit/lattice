# The relay image of docs/specs/operations/04-relay.md, "Container image".
# The build context holds the released static binaries as <arch>/lattice-relay, so
# nothing is compiled or run here and every platform builds on any host.
FROM scratch
ARG TARGETARCH
COPY ${TARGETARCH}/lattice-relay /lattice-relay
USER 65532:65532
EXPOSE 7000/udp 7001/tcp
ENTRYPOINT ["/lattice-relay"]
CMD ["--listen", "0.0.0.0:7000", "--status", "0.0.0.0:7001"]
