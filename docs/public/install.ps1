# Installs a prebuilt codebot binary from GitHub releases.
#
#   irm https://codebot.alejo-ortega.xyz/install.ps1 | iex
#
# $env:CODEBOT_VERSION      release to install, e.g. 0.3.0 (default: latest)
# $env:CODEBOT_INSTALL_DIR  destination directory (default: ~\.local\bin)
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    if ($env:OS -ne 'Windows_NT' -or -not [Environment]::Is64BitOperatingSystem) {
        throw 'This installer needs 64-bit Windows. On Linux use install.sh. macOS binaries are temporarily paused.'
    }
    $releases = 'https://github.com/alejo-ortega/codebot/releases'
    $archive = 'codebot-x86_64-pc-windows-msvc.zip'
    $version = if ($env:CODEBOT_VERSION) { $env:CODEBOT_VERSION } else { 'latest' }
    $url = if ($version -eq 'latest') { "$releases/latest/download" } else { "$releases/download/v$($version -replace '^v')" }
    $dir = if ($env:CODEBOT_INSTALL_DIR) { $env:CODEBOT_INSTALL_DIR } else { Join-Path $env:USERPROFILE '.local\bin' }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) "codebot-$([Guid]::NewGuid())"
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        Write-Host "Downloading codebot ($version)"
        foreach ($file in $archive, "$archive.sha256") {
            try { Invoke-WebRequest -UseBasicParsing "$url/$file" -OutFile "$tmp\$file" }
            catch { throw "Could not download $url/$file (see $releases for available versions): $_" }
        }
        $expected = (Get-Content "$tmp\$archive.sha256" -Raw).Trim().Split(' ')[0]
        if ((Get-FileHash "$tmp\$archive" -Algorithm SHA256).Hash -ne $expected) {
            throw 'Checksum mismatch, nothing was installed'
        }
        Expand-Archive "$tmp\$archive" "$tmp\out"
        $installed = & "$tmp\out\codebot.exe" --version
        if ($LASTEXITCODE -ne 0) { throw 'The downloaded binary does not run on this system' }

        $dir = (New-Item -ItemType Directory -Force $dir).FullName
        $exe = Join-Path $dir 'codebot.exe'
        # Windows cannot overwrite a running program, but it can rename one.
        Remove-Item "$exe.*.old" -ErrorAction SilentlyContinue
        $old = $null
        if (Test-Path -LiteralPath $exe) {
            $old = "$exe.$([Guid]::NewGuid()).old"
            Move-Item -LiteralPath $exe $old
        }
        try { Copy-Item -LiteralPath "$tmp\out\codebot.exe" $exe }
        catch {
            if ($old) { Move-Item -LiteralPath $old $exe -Force }
            throw
        }
        if ($old) { Remove-Item -LiteralPath $old -ErrorAction SilentlyContinue }
    }
    finally { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue }

    Write-Host "Installed $installed to $exe"
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Write-Warning 'codebot needs Git at runtime, please install it'
    }
    if (($env:PATH -split ';').TrimEnd('\') -notcontains $dir.TrimEnd('\')) {
        Write-Host "`n$dir is not on your PATH. Add it, then open a new terminal:"
        Write-Host "  [Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';$dir', 'User')"
    }
    if ($old) {
        Write-Host "`nTo finish upgrading, restart a running server and update the skill if you use it:"
        Write-Host "  codebot stop`n  codebot start`n  codebot skill update"
    } else {
        Write-Host "`nNext, from any Git checkout:"
        Write-Host "  codebot start`n  codebot add .`n  codebot index"
    }
}
