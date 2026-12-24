# Releasing

The server, the image and the packages share one version.

1. Write the new version everywhere: `python3 scripts/version.py 0.2.0`
2. Add it to `CHANGELOG.md` and `sdk/CHANGELOG.md`, under `## 0.2.0`.
3. Merge that, then tag it: `git tag v0.2.0 && git push origin v0.2.0`

[`release.yml`](.github/workflows/release.yml) runs every check again, then publishes:

| What | Where |
|---|---|
| The server | `ghcr.io/wanzalabs/allez`, tagged `0.2.0`, `0.2` and `latest` |
| `@allezrtc/client` and `@allezrtc/react` | npm |
| `allez` | pub.dev |

If one of them fails, run its job again. It publishes nothing while the repository is private.

**A published version can't be changed.** Fix a mistake with a new version.

## The first release

npm and pub.dev let a workflow publish only packages that exist already. So the first version is published by hand, by an owner of the accounts:

```bash
# npm: sign in with `npm login` first
cd web && pnpm install && pnpm --filter "./packages/*" build
pnpm --filter @allezrtc/client publish
pnpm --filter @allezrtc/react publish

# pub.dev
cd sdk && flutter pub publish
```

Then connect both to the workflow, so no password or token is kept anywhere:

- **npm:** in the settings of each package, add a trusted publisher: GitHub Actions, `wanzalabs/allez`, `release.yml`, environment `npm`.
- **pub.dev:** in the admin page of the package, turn on publishing from GitHub Actions: `wanzalabs/allez`, tag pattern `v{{version}}`, environment `pub.dev`.
- **GitHub:** make the environments `npm` and `pub.dev`, and require a review in both.

After the first tag, make the image public: in the organization's packages, open `allez`, then its settings.
