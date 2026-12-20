# Builds the release and puts everything a release needs into dist\<version>:
#   Meniscus-<version>-x64.zip   the program with its licences and documents
#   Meniscus.exe                 the same program on its own
#   SHA256SUMS.txt               checksums of both
#   RELEASE_NOTES.md             the section of CHANGELOG.md for this version
# Works with Windows PowerShell 5.1 and PowerShell 7. Run it from anywhere.

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    $utf8 = New-Object System.Text.UTF8Encoding $false
    $metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'meniscus').version
    $out = Join-Path $root "dist\$version"
    $stage = Join-Path $out 'stage'

    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'The release build failed.' }

    if (Test-Path $out) { Remove-Item $out -Recurse -Force }
    New-Item -ItemType Directory $stage | Out-Null
    Copy-Item target\release\meniscus.exe (Join-Path $stage 'Meniscus.exe')
    Copy-Item assets\fonts\Inter-LICENSE.txt, README.md, CHANGELOG.md, SUPPORT.md $stage
    Copy-Item LICENSE-MIT, LICENSE-APACHE $stage

    # Licence texts of every crate compiled into the program. Crates that only run during the build, such as procedural macros, are left out.
    $inside = cargo tree --locked -e normal,no-proc-macro --target x86_64-pc-windows-msvc --prefix none -f '{p}' |
        ForEach-Object { ($_ -replace ' \(\*\)$', '').Trim() } | Where-Object { $_ -and $_ -notlike 'meniscus *' } | Sort-Object -Unique
    $notices = New-Object System.Text.StringBuilder
    [void]$notices.AppendLine('Meniscus contains the following third-party software.')
    [void]$notices.AppendLine('The typeface Inter is covered by Inter-LICENSE.txt next to this file.')
    foreach ($entry in $inside) {
        $name, $ver = $entry -split ' v', 2
        $package = $metadata.packages | Where-Object { $_.name -eq $name -and $_.version -eq $ver }
        $dir = Split-Path $package.manifest_path
        [void]$notices.AppendLine()
        [void]$notices.AppendLine(('=' * 100))
        [void]$notices.AppendLine("$name $ver, licence: $($package.license)")
        if ($package.repository) { [void]$notices.AppendLine($package.repository) }
        [void]$notices.AppendLine(('=' * 100))
        $texts = Get-ChildItem $dir -File | Where-Object Name -match '^(LICEN[CS]E|COPYING|NOTICE)' | Sort-Object Name
        if (-not $texts) { [void]$notices.AppendLine('The crate carries no licence file; its licence is named above.') }
        foreach ($t in $texts) {
            [void]$notices.AppendLine("--- $($t.Name)")
            [void]$notices.AppendLine([IO.File]::ReadAllText($t.FullName).Trim())
        }
    }
    [IO.File]::WriteAllText((Join-Path $stage 'THIRD-PARTY-NOTICES.txt'), $notices.ToString(), $utf8)

    $zip = Join-Path $out "Meniscus-$version-x64.zip"
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
    Copy-Item (Join-Path $stage 'Meniscus.exe') $out
    Remove-Item $stage -Recurse -Force

    $sums = Get-ChildItem $out -File | ForEach-Object { "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)" }
    [IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), ($sums -join "`n") + "`n", $utf8)

    # The notes of this version from the changelog, up to the next version.
    $changelog = [IO.File]::ReadAllText((Join-Path $root 'CHANGELOG.md'))
    $match = [regex]::Match($changelog, "(?ms)^## $([regex]::Escape($version))\b.*?$\r?\n(.*?)(?=^## |\z)")
    if (-not $match.Success) { throw "CHANGELOG.md has no section for $version." }
    $notes = "$($match.Groups[1].Value.Trim())`n`n## Download`n`nUnpack ``Meniscus-$version-x64.zip`` and start ``Meniscus.exe``. Compare the download with ``SHA256SUMS.txt``. The program is not code-signed, so SmartScreen may warn about it.`n`nHelp and support: https://discord.gg/dhN5KAsaSe`n"
    [IO.File]::WriteAllText((Join-Path $out 'RELEASE_NOTES.md'), $notes, $utf8)

    Get-ChildItem $out | Format-Table Name, Length -AutoSize
}
finally {
    Pop-Location
}
