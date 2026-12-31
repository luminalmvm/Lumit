# The programs in the Windows bundle that are Lumit's own, so the ones that carry
# Lumit's name and version and that get signed. Everything else, such as FFmpeg
# and Flutter, stays as its own project left it. SignPath's `app` configuration
# lists the same paths.
$OwnFiles = [ordered]@{
    'lumit.exe'              = 'Lumit'
    'lumit-ofx-broker.exe'   = 'Lumit OFX plugins'
    'lumit-aplug-broker.exe' = 'Lumit audio plugins'
    'lumit-media-broker.exe' = 'Lumit media reader'
    'lib\lumit-cli.exe'      = 'Lumit command line'
    'lib\lumit_bridge.dll'   = 'Lumit engine'
    'Resolve\LumitPreview.ofx.bundle\Contents\Win64\LumitPreview.ofx' = 'Lumit preview plugin'
}

# Cargo gives a Windows program no name or version, and SignPath refuses one
# without them. Every file gets the same version.
function Set-OwnVersion([string]$bundle, [string]$version) {
    $rc = Get-Item "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe" | Select-Object -Last 1
    if (-not $rc) { throw 'rc.exe not found. It comes with the Windows SDK.' }
    Add-Type -Namespace Lumit -Name Resources -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
public static extern IntPtr BeginUpdateResourceW(string file, bool deleteExisting);
[DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
public static extern bool UpdateResourceW(IntPtr update, IntPtr type, IntPtr name, ushort language, byte[] data, int size);
[DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
public static extern bool EndUpdateResourceW(IntPtr update, bool discard);
'@
    $numbers = ($version -split '[-+]')[0].Replace('.', ',') + ',0'
    $work = Join-Path ([IO.Path]::GetTempPath()) "lumit-version-$PID"
    New-Item -ItemType Directory -Force $work | Out-Null
    try {
        foreach ($file in $OwnFiles.Keys) {
            $path = Join-Path $bundle $file
            $name = Split-Path -Leaf $file
            Set-Content -Encoding Ascii "$work\version.rc" @"
1 VERSIONINFO
FILEVERSION $numbers
PRODUCTVERSION $numbers
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Lumit"
      VALUE "FileDescription", "$($OwnFiles[$file])"
      VALUE "FileVersion", "$version"
      VALUE "InternalName", "$([IO.Path]::GetFileNameWithoutExtension($name))"
      VALUE "LegalCopyright", "Copyright (C) 2026 Lumit contributors. GPL-3.0-only."
      VALUE "OriginalFilename", "$name"
      VALUE "ProductName", "Lumit"
      VALUE "ProductVersion", "$version"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"@
            & $rc /nologo /fo "$work\version.res" "$work\version.rc"
            if ($LASTEXITCODE -ne 0) { throw "rc failed for $file" }
            # A .res opens with an empty 32-byte entry. The next one gives the
            # size of its data, then of its own header.
            $res = [IO.File]::ReadAllBytes("$work\version.res")
            $size = [BitConverter]::ToInt32($res, 32)
            $start = 32 + [BitConverter]::ToInt32($res, 36)
            $data = [byte[]]$res[$start..($start + $size - 1)]
            $update = [Lumit.Resources]::BeginUpdateResourceW($path, $false)
            # 16 is RT_VERSION, 0x409 the language the Flutter runner's own is in.
            if ($update -eq [IntPtr]::Zero -or
                -not [Lumit.Resources]::UpdateResourceW($update, [IntPtr]16, [IntPtr]1, 0x409, $data, $size) -or
                -not [Lumit.Resources]::EndUpdateResourceW($update, $false)) {
                throw "Could not write the version into $file"
            }
            $info = (Get-Item $path).VersionInfo
            if ($info.ProductName -cne 'Lumit' -or $info.ProductVersion -cne $version) {
                throw "$file says it is $($info.ProductName) $($info.ProductVersion)"
            }
        }
    } finally {
        Remove-Item -Recurse -Force $work
    }
    Write-Host "Named $($OwnFiles.Count) files Lumit $version"
}
