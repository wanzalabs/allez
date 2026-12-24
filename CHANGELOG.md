# Changelog

The server, the SDKs and the Docker image share one version. Use the same `0.x` for all of them: until 1.0, a new `0.x` may change the protocol, and a new `0.x.y` doesn't.

## Unreleased

- Flutter: `atFrame` could give data up to two frames late. It now matches the frame on screen, or the one before it.

## 0.1.1

- Web: `atFrame` and `useDataAtFrame` could be up to two frames late. They now match the frame on screen, or the one before it.

## 0.1.0

The first release.
