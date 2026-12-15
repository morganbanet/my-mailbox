# Builds the Ubuntu/Linux packages with Docker, from Windows (or anywhere Docker runs).
# The .deb and AppImage land in linux\out.
# (Docker prints its progress on stderr, so failures are judged by its exit code.)
$root = Split-Path -Parent $PSScriptRoot
docker build -t my-mailbox-linux -f "$root\linux\Dockerfile" $root
if ($LASTEXITCODE -ne 0) { Write-Error "The build image could not be made."; exit 1 }
docker run --rm `
  -v "${root}:/src:ro" `
  -v "$root\linux\out:/out" `
  -v my-mailbox-cargo:/root/.cargo/registry `
  -v my-mailbox-target:/build/app/src-tauri/target `
  my-mailbox-linux
if ($LASTEXITCODE -ne 0) { Write-Error "The Linux build failed."; exit 1 }
