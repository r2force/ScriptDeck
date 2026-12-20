param([switch]$Smoke, [switch]$RequireSignature)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $thumbprint = $env:ScriptDeckPublisherThumbprint
    if ($RequireSignature -and !$thumbprint) { throw 'Release requires ScriptDeckPublisherThumbprint and its trusted signing certificate.' }
    if ($thumbprint -and $thumbprint -notmatch '^[0-9A-Fa-f]{40}$') { throw 'Invalid signing certificate thumbprint.' }
    $root = Join-Path (Get-Location).Path 'staging/ScriptDeck'
    if (Test-Path $root) { Remove-Item $root -Recurse -Force }
    foreach ($name in 'Desktop', 'Admin', 'Service') {
        dotnet publish "src/$name/$name.csproj" -c Release -r win-x64 --self-contained true -o (Join-Path $root $name)
        if ($LASTEXITCODE -ne 0) { throw "publish failed: $name ($LASTEXITCODE)" }
    }
    Copy-Item README.md, LICENSE, THIRD-PARTY-NOTICES.md -Destination $root
    [string[]]$paths = Get-ChildItem $root -Recurse -File -Force | ForEach-Object {
        [IO.Path]::GetRelativePath($root, $_.FullName).Replace('\', '/')
    }
    [Array]::Sort($paths, [StringComparer]::Ordinal)
    $paths | ForEach-Object {
        $hash = (Get-FileHash -LiteralPath (Join-Path $root $_) -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $_"
    } | Set-Content -LiteralPath (Join-Path $root 'SHA256SUMS.txt') -Encoding utf8NoBOM
    if ($thumbprint) {
        $certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$thumbprint"
        if (!$certificate.HasPrivateKey) { throw 'The release signing certificate has no private key.' }
        $catalog = Join-Path (Split-Path $root) 'ScriptDeck.cat'
        if (Test-Path $catalog) { Remove-Item $catalog -Force }
        $members = Get-ChildItem -LiteralPath $root -Force | Select-Object -ExpandProperty FullName
        New-FileCatalog -Path $members -CatalogFilePath $catalog -CatalogVersion 2 | Out-Null
        $signature = Set-AuthenticodeSignature -LiteralPath $catalog -Certificate $certificate -HashAlgorithm SHA256
        if ($signature.Status -ne 'Valid') { throw "Catalog signature did not validate: $($signature.StatusMessage)" }
        Move-Item -LiteralPath $catalog -Destination $root
    }
    $zip = Join-Path (Get-Location).Path 'ScriptDeck-win-x64.zip'
    if (Test-Path $zip) { Remove-Item $zip -Force }
    [IO.Compression.ZipFile]::CreateFromDirectory($root, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
    if ($Smoke) {
        $temp = [IO.Directory]::CreateTempSubdirectory('ScriptDeck-')
        try {
            [IO.Compression.ZipFile]::ExtractToDirectory($zip, $temp.FullName)
            $extracted = Join-Path $temp.FullName 'ScriptDeck'
            foreach ($path in 'Service/ScriptDeck.Service.exe', 'Desktop/ScriptDeck.exe') {
                $stderr = Join-Path $temp.FullName 'smoke.stderr'
                $process = Start-Process -FilePath (Join-Path $extracted $path) -ArgumentList '--smoke' -RedirectStandardError $stderr -PassThru
                if (!$process.WaitForExit(60000)) { $process.Kill(); $process.WaitForExit(); throw "Smoke timed out: $path" }
                if ($process.ExitCode -ne 0) {
                    Get-Content $stderr | ForEach-Object { Write-Host "::error::$_" }
                    throw "Smoke failed: $path ($($process.ExitCode))"
                }
            }
            if (!(Test-Path (Join-Path $extracted 'Admin/ScriptDeck.Admin.exe') -PathType Leaf)) { throw 'Admin missing from ZIP' }
        } finally { $temp.Delete($true) }
    }
} finally { Pop-Location }
