[CmdletBinding(DefaultParameterSetName = 'Build')]
param(
    [Parameter(ParameterSetName = 'Build', Position = 0)]
    [datetime]$BuildTime = (Get-Date),
    [Parameter(ParameterSetName = 'Build')]
    [switch]$NoBundle,
    [Parameter(ParameterSetName = 'Build')]
    [switch]$DryRun,
    [Parameter(ParameterSetName = 'Build')]
    [string]$OutputRoot = (Join-Path $PSScriptRoot 'release'),

    [Parameter(Mandatory, ParameterSetName = 'Verify')]
    [ValidateNotNullOrEmpty()]
    [string]$Verify
)

$ErrorActionPreference = 'Stop'
$utf8 = [Text.UTF8Encoding]::new($false, $true)
$noticesName = 'THIRD-PARTY-NOTICES.txt'

# These crates omit their MIT license files. Keep the exact upstream headers and
# pinned sources together, with one copy of the shared permission and warranty text.
function Get-SupplementalMitLicense($Package) {
    $key = "$($Package.name) $($Package.version)"
    if ($Package.license -ne 'MIT') { throw "Recheck license for $key" }
    $mit = @'
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
'@
    if ($key -in @('seahash 4.1.0', 'tree-sitter-diff 0.1.0')) {
        if (!$Package.authors) { throw "Missing authors for $key" }
        return "Authors per Cargo.toml: " + ($Package.authors -join ', ') + "`n`n$mit"
    }

    $sources = @{
        'taffy-0.16.1' = @(
            'https://raw.githubusercontent.com/DioxusLabs/taffy/d0ab9cf7344d702d2d24774d31e5237bde989c14/LICENSE'
            "MIT License`n`nCopyright (c) 2018 Visly Inc.`nCopyright (c) 2026 Taffy Authors"
        )
        'tree-sitter-bash-0.23.3' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-bash/487734f87fd87118028a65a4599352fa99c9cde8/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2017 Max Brunsfeld"
        )
        'tree-sitter-cpp-0.23.4' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-cpp/f41e1a044c8a84ea9fa8577fdd2eab92ec96de02/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2014 Max Brunsfeld"
        )
        'tree-sitter-css-0.23.2' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-css/c0d581e32d183a536731ed6c3a72758b27e20411/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2018 Max Brunsfeld"
        )
        'tree-sitter-go-0.23.4' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-go/3c3775faa968158a8b4ac190a7fda867fd5fb748/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2014 Max Brunsfeld"
        )
        'tree-sitter-html-0.23.2' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-html/5a5ca8551a179998360b4a4ca2c0f366a35acc03/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2014 Max Brunsfeld"
        )
        'tree-sitter-java-0.23.5' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-java/94703d5a6bed02b98e438d7cad1136c01a60ba2c/LICENSE'
            "MIT License`n`nCopyright (c) 2017 Ayman Nadeem"
        )
        'tree-sitter-javascript-0.23.1' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-javascript/3a837b6f3658ca3618f2022f8707e29739c91364/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2014 Max Brunsfeld"
        )
        'tree-sitter-json-0.24.8' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-json/ee35a6ebefcef0c5c416c0d1ccec7370cfca5a24/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2014 Max Brunsfeld"
        )
        'tree-sitter-md-0.5.4' = @(
            'https://raw.githubusercontent.com/tree-sitter-grammars/tree-sitter-markdown/41ff24a6c775492c543b09228aeb98d1cd2b3a0f/LICENSE'
            "MIT License`n`nCopyright (c) 2021 Matthias Deiml"
        )
        'tree-sitter-python-0.23.6' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-python/bffb65a8cfe4e46290331dfef0dbf0ef3679de11/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2016 Max Brunsfeld"
        )
        'tree-sitter-toml-ng-0.7.0' = @(
            'https://raw.githubusercontent.com/tree-sitter-grammars/tree-sitter-toml/64b56832c2cffe41758f28e05c756a3a98d16f41/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) Ika <ikatyang@gmail.com> (https://github.com/ikatyang)"
        )
        'tree-sitter-typescript-0.23.2' = @(
            'https://raw.githubusercontent.com/tree-sitter/tree-sitter-typescript/f975a621f4e7f532fe322e13c4f79495e0a7b2e7/LICENSE'
            "The MIT License (MIT)`n`nCopyright (c) 2017 Max Brunsfeld"
        )
    }
    $name = "$($Package.name)-$($Package.version)"
    if (!$sources.ContainsKey($name)) { throw "Missing license file: $key" }
    $url, $header = $sources[$name]
    return "$name  $url`n$header`n`n$mit"
}

function Write-ThirdPartyNotices {
    param([string]$Target, $Metadata, [string]$Destination)

    $tree = & cargo tree --locked -p repowing-ui --target $Target --edges normal --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0 -or ($tree -match '^(webview2|tauri |tauri-|wry )')) { throw 'Check the native dependency tree.' }
    $selected = @{}
    foreach ($row in $tree) {
        if ($row -notmatch '^([^ ]+) v([^ ]+)') { throw "Unexpected cargo tree line: $row" }
        if ($Matches[1] -in @('repowing-ui', 'repowing-core', 'repowing-terminal')) { continue }
        $selected["$($Matches[1]) $($Matches[2])"] = $Matches[1]
    }
    if ($selected.Values -cnotcontains 'gpui-kit') { throw "Missing GPUI Kit dependency." }

    $packages = @{}
    foreach ($pkg in $Metadata.packages) {
        $key = "$($pkg.name) $($pkg.version)"
        if (!$selected.ContainsKey($key)) { continue }
        if ($packages.ContainsKey($key)) { throw "Ambiguous Cargo package: $key" }
        $packages[$key] = $pkg
    }

    # These resources are compiled into Hayro in addition to its Rust code.
    $assets = @{
        'hayro-font' = 'assets/LICENSE_FOXIT'
        'hayro-cmap' = 'assets/LICENSE.txt'
        'hayro-interpret' = 'assets/CGATS_LICENSE.txt'
        'hayro-jpeg2000' = 'assets/LICENSE.txt'
    }
    $sections = [Collections.Specialized.OrderedDictionary]::new([StringComparer]::Ordinal)
    $output = [Text.StringBuilder]::new()
    [void]$output.AppendLine("repowing - Third-party notices ($Target)")
    [void]$output.AppendLine("Source for each unmodified package: https://crates.io/crates/<name>/<version>")
    [void]$output.AppendLine("MPL 2.0 source: https://crates.io/api/v1/crates/option-ext/0.2.0/download")
    [void]$output.AppendLine("For dual-licensed packages below, one or more permitted licenses are reproduced.").AppendLine()
    $apache = @('accesskit 0.24.1','accesskit_consumer 0.38.0','accesskit_windows 0.34.0',
        'gpui-kit 1.0.0','gpui-kit-assets 1.0.0','lyon_geom 1.0.20','lyon_path 1.0.19',
        'mac 0.1.1','profiling 1.0.18','profiling-procmacros 1.0.18','svg_fmt 0.4.5')
    foreach ($key in ($selected.Keys | Sort-Object)) {
        $pkg = $packages[$key]
        if (!$pkg.license) { throw "Missing package or license metadata: $key" }
        $dir = Split-Path -Parent $pkg.manifest_path
        $files = @(Get-ChildItem -LiteralPath $dir -File | Where-Object {
            $_.Name -match '^(license|licence|unlicense|copyright|copying|notice)([-._]|$)'
        } | Sort-Object Name | Select-Object -ExpandProperty Name)
        if ($key -ceq 'alloc-stdlib 0.2.4' -and !$files.Count) {
            # The subcrate omits the LICENSE from the root of dropbox/rust-alloc-no-stdlib.
            # Verified against LICENSE at its published commit ae42d22078b98549e987d2f03d12df7b984fde47.
            $dir = Split-Path -Parent $packages['alloc-no-stdlib 2.0.4'].manifest_path
            $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $dir 'LICENSE')).Hash
            if ($hash -cne 'C0C56F26D9C051CAC4D200C34C84E7AE9AAA853E01A982A1DF08B09931E518AE') {
                throw 'Recheck the alloc-stdlib license against its published commit.'
            }
            $files = @('LICENSE')
        }
        $extra = @{}
        if ($apache -ccontains $key) {
            if ($pkg.license -notmatch 'Apache-2.0') { throw "Recheck license for $key" }
            $extra['Apache-2.0'] = [IO.File]::ReadAllText((Join-Path (Split-Path -Parent $packages['gpui-component 1.0.0'].manifest_path) 'LICENSE-APACHE'), $utf8)
        } elseif ($key -in @('rust-i18n-macro 4.2.4', 'rust-i18n-support 4.2.4')) {
            $dir = Split-Path -Parent $packages['rust-i18n 4.2.4'].manifest_path
            $files = @('LICENSE')
        } elseif (!$files.Count) {
            $extra['MIT'] = Get-SupplementalMitLicense $pkg
        }
        if (!$extra.Count -and !($files -match '^(un)?licen[cs]e|^copying')) { throw "Missing license file: $key" }
        if ($assets.ContainsKey($pkg.name)) { $files += $assets[$pkg.name] }
        [void]$output.AppendLine("$key  $($pkg.license)")
        foreach ($file in ($files + @($extra.Keys))) {
            $text = if ($extra.ContainsKey($file)) { $extra[$file] } else { [IO.File]::ReadAllText((Join-Path $dir $file), $utf8) }
            $text = $text.Replace("`r`n", "`n").TrimEnd()
            if (!$text) { throw "Empty file: $key $file" }
            if (!$sections.Contains($text)) { $sections[$text] = [Collections.Generic.List[string]]::new() }
            $sections[$text].Add("$key / $file")
        }
    }
    foreach ($entry in $sections.GetEnumerator()) {
        [void]$output.AppendLine().AppendLine(('=' * 72))
        foreach ($label in $entry.Value) { [void]$output.AppendLine($label) }
        [void]$output.AppendLine().AppendLine($entry.Key)
    }
    [IO.File]::WriteAllText($Destination, $output.ToString().Replace("`r`n", "`n"), $utf8)
    return $selected.Count
}

function Get-InstallerSource {
    @'
Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 16
!include MUI2.nsh
!include LogicLib.nsh
!include Win\COM.nsh

; A separate identifier lets packaging tests run alongside an installed copy.
!ifndef APP
  !define APP "repowing"
!endif
!define EXE "repowing-desktop.exe"
!define NOTICES "THIRD-PARTY-NOTICES.txt"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
!define LOCATION "Software\repowing\${APP}"
Name "${APP}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\${APP}"
InstallDirRegKey HKCU "${LOCATION}" ""
VIProductVersion "${NUMERIC}"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "repowing"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

!macro Fail Reason
  MessageBox MB_ICONSTOP|MB_OK "${Reason}" /SD IDOK
  SetErrorLevel 1
  Abort
!macroend

!macro RestoreFile FileName
  Delete "$INSTDIR\${FileName}"
  IfFileExists "$stage\${FileName}.old" 0 +2
    Rename "$stage\${FileName}.old" "$INSTDIR\${FileName}"
!macroend

!macro ReplaceFile FileName Failed
  ClearErrors
  IfFileExists "$INSTDIR\${FileName}" 0 +3
    Rename "$INSTDIR\${FileName}" "$stage\${FileName}.old"
    IfErrors ${Failed}
  Rename "$stage\${FileName}" "$INSTDIR\${FileName}"
  ${If} ${Errors}
    !insertmacro RestoreFile "${FileName}"
    Goto ${Failed}
  ${EndIf}
!macroend

!macro RemoveLink Link
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${Link}",0).r2'
      ${If} $2 = 0
        ${IShellLink::GetPath} $0 '(.r3,${NSIS_MAX_STRLEN},0,0).r2'
        ${If} $2 = 0
        ${AndIf} $3 == "$INSTDIR\${EXE}"
          Delete "${Link}"
        ${EndIf}
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

Var stage
Section "repowing"
  SetShellVarContext current
  ReadRegStr $0 HKCU "${LOCATION}" ""
  ${If} $0 != ""
  ${AndIf} $0 != $INSTDIR
    !insertmacro Fail "已有安装，请使用原目录 $0 或先卸载旧版本。"
  ${EndIf}
  ; The previous Windows installer used the same location, EXE and uninstaller.
  ${If} $0 != $INSTDIR
    IfFileExists "$INSTDIR\${EXE}" occupied
    IfFileExists "$INSTDIR\uninstall.exe" occupied
    IfFileExists "$INSTDIR\${NOTICES}" occupied clean
    occupied:
      !insertmacro Fail "目录存在同名文件，请选择新的安装目录。"
    clean:
  ${EndIf}
  ClearErrors
  SetOutPath "$INSTDIR"
  GetTempFileName $stage "$INSTDIR"
  IfErrors failed
  Delete "$stage"
  SetOutPath "$stage"
  IfErrors failed
  File "/oname=${EXE}" "${BINARY}"
  File "/oname=${NOTICES}" "${LICENSES}"
  WriteUninstaller "$stage\uninstall.exe"
  SetOutPath "$INSTDIR"
  IfErrors failed
  ; Rename on the same volume so a sharing violation cannot truncate the old binary.
  !insertmacro ReplaceFile "${EXE}" failed
  !insertmacro ReplaceFile "${NOTICES}" restoreExe
  !insertmacro ReplaceFile "uninstall.exe" restoreNotices
  Delete "$stage\${EXE}.old"
  Delete "$stage\${NOTICES}.old"
  Delete "$stage\uninstall.exe.old"
  RMDir "$stage"
  ClearErrors
  WriteRegStr HKCU "${LOCATION}" "" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "repowing"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" '$\"$INSTDIR\${EXE}$\"'
  WriteRegStr HKCU "${KEY}" "MainBinaryName" "${EXE}"
  WriteRegStr HKCU "${KEY}" "InstallLocation" '$\"$INSTDIR$\"'
  WriteRegStr HKCU "${KEY}" "UninstallString" '$\"$INSTDIR\uninstall.exe$\"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '$\"$INSTDIR\uninstall.exe$\" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  CreateShortCut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"
  IfErrors registrationFailed
  ; Keep an existing desktop shortcut, including any user customizations.
  IfFileExists "$DESKTOP\${APP}.lnk" done
  CreateShortCut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
  IfErrors registrationFailed
  Goto done

  registrationFailed:
    !insertmacro Fail "应用已复制，注册失败。请检查当前用户权限后重试。"
  restoreNotices:
    !insertmacro RestoreFile "${NOTICES}"
  restoreExe:
    !insertmacro RestoreFile "${EXE}"
  failed:
    ${If} $stage != ""
      Delete "$stage\${EXE}"
      Delete "$stage\${NOTICES}"
      Delete "$stage\uninstall.exe"
      RMDir "$stage"
    ${EndIf}
    !insertmacro Fail "无法安装，请关闭 repowing 并检查目录权限与可用空间。"
  done:
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ReadRegStr $0 HKCU "${LOCATION}" ""
  ${If} $0 != $INSTDIR
    !insertmacro Fail "此卸载程序与当前安装目录不符。"
  ${EndIf}
  ClearErrors
  Delete "$INSTDIR\${EXE}"
  IfErrors 0 removed
    !insertmacro Fail "请先关闭 repowing，再重试卸载。"
  removed:
  Delete "$INSTDIR\${NOTICES}"
  !insertmacro RemoveLink "$SMPROGRAMS\${APP}.lnk"
  !insertmacro RemoveLink "$DESKTOP\${APP}.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegValue HKCU "${LOCATION}" ""
  DeleteRegValue HKCU "${LOCATION}" "Installer Language"
  DeleteRegKey /ifempty HKCU "${LOCATION}"
  DeleteRegKey /ifempty HKCU "Software\repowing"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
'@
}

function New-WindowsInstaller {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][string]$Executable,
        [Parameter(Mandatory)][string]$Notices,
        [Parameter(Mandatory)][string]$Output,
        [ValidatePattern('^repowing(-Acceptance(?:-[a-zA-Z0-9]+)?)?$')]
        [string]$AppName = 'repowing'
    )

    $compiler = Get-Command makensis.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
    if (!$compiler) {
        $compiler = @(
            "${env:ProgramFiles(x86)}\NSIS\makensis.exe",
            "$env:ProgramFiles\NSIS\makensis.exe",
            "$env:LOCALAPPDATA\tauri\NSIS-3.13\makensis.exe",
            "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
        ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    }
    if (!$compiler) { throw 'Install NSIS 3 with makensis.exe on PATH, or use -NoBundle.' }

    $binary = Get-Item -LiteralPath $Executable
    $version = $binary.VersionInfo
    if ($version.ProductName -ne 'repowing' -or $version.FileVersion -notmatch '^1\.0\.0\.\d{8}$') {
        throw 'Expected a versioned repowing executable.'
    }
    $numeric = '1.0.{0}.{1}' -f $version.FileBuildPart, $version.FilePrivatePart
    $paths = @($binary.FullName, (Get-Item -LiteralPath $Notices).FullName,
        $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output),
        (Get-Item -LiteralPath "$PSScriptRoot/src/repowing-ui/windows/repowing.ico").FullName)
    # NSIS treats dollar signs as escapes when expanding preprocessor defines.
    if ($paths -match '\$') { throw 'Choose build paths without a dollar sign for NSIS.' }

    # Both the release and the acceptance test use their own staging directory.
    $scriptPath = "$Output.nsi"
    try {
        [IO.File]::WriteAllText($scriptPath, (Get-InstallerSource), $utf8)
        & $compiler /V2 /INPUTCHARSET UTF8 "/DAPP=$AppName" "/DVERSION=$($version.FileVersion)" "/DNUMERIC=$numeric" `
            "/DBINARY=$($paths[0])" "/DLICENSES=$($paths[1])" "/DOUTPUT=$($paths[2])" "/DICON=$($paths[3])" $scriptPath
        if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $Output -PathType Leaf)) {
            throw "NSIS build failed (exit code $LASTEXITCODE)."
        }
    } finally {
        [IO.File]::Delete($scriptPath)
    }
}

# Rebuild the installer with a unique name to isolate HKCU keys and shortcuts.
function Test-WindowsRelease([string]$ReleaseDirectory) {
    $root = (Get-Item -LiteralPath $ReleaseDirectory).FullName
    $manifest = Get-Content -Raw -LiteralPath "$root/release.json" -Encoding UTF8 | ConvertFrom-Json
    if ($manifest.ui -ne 'gpui-kit' -or $manifest.version -notmatch '^1\.0\.0\.\d{8}$' -or
        $manifest.target -notmatch '^(\w+)-pc-windows-msvc$') { throw 'Invalid release metadata.' }
    $stem = "repowing_$($manifest.version)_$($Matches[1])"
    $files = @("$stem.exe", $noticesName, "$stem-setup.exe")
    if ($manifest.files.Count -ne $files.Count) { throw 'Expected a bundled release.' }
    foreach ($name in $files) {
        $entry = @($manifest.files | Where-Object { $_.name -eq $name })
        if ($entry.Count -ne 1 -or (Get-FileHash -LiteralPath "$root/$name").Hash -ne $entry[0].sha256) {
            throw "Invalid checksum or missing entry: $name"
        }
    }
    $binary = Get-Item -LiteralPath "$root/$stem.exe"
    if ($binary.VersionInfo.FileVersion -ne $manifest.version) { throw 'Unexpected file version.' }

    $id = 'repowing-Acceptance-' + [Guid]::NewGuid().ToString('N')
    $temp = Join-Path ([IO.Path]::GetTempPath()) $id
    $install = Join-Path $temp 'Program Files'
    $app = Join-Path $install 'repowing-desktop.exe'
    $uninstall = Join-Path $install 'uninstall.exe'
    $setup = Join-Path $temp "$id.exe"
    $key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$id"
    $location = "HKCU:\Software\repowing\$id"
    $menuLink = Join-Path ([Environment]::GetFolderPath('Programs')) "$id.lnk"
    $desktopLink = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) "$id.lnk"
    foreach ($path in $temp, $key, $location, $menuLink, $desktopLink) {
        if (Test-Path -LiteralPath $path) { throw "Acceptance test collision: $path" }
    }

    function Invoke-InstallerCheck([string]$File, [string]$Arguments, [int]$Expected = 0) {
        $child = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -WindowStyle Hidden
        if (!$child.WaitForExit(60000)) { throw "Installer timeout: $File" }
        if ($child.ExitCode -ne $Expected) { throw "Unexpected exit $($child.ExitCode) from $File" }
    }

    function Assert-InstalledFiles {
        if ((Get-ItemProperty -LiteralPath $key).DisplayVersion -ne $manifest.version -or
            (Get-ItemProperty -LiteralPath $key).InstallLocation -ne ('"' + $install + '"') -or
            (Get-FileHash -LiteralPath $app).Hash -ne (Get-FileHash -LiteralPath $binary.FullName).Hash -or
            (Get-FileHash -LiteralPath "$install/$($files[1])").Hash -ne (Get-FileHash -LiteralPath "$root/$($files[1])").Hash) {
            throw 'Installed files or registration differ from release.'
        }
        $shell = New-Object -ComObject WScript.Shell
        foreach ($link in $menuLink, $desktopLink) {
            if (!(Test-Path -LiteralPath $link -PathType Leaf) -or $shell.CreateShortcut($link).TargetPath -ne $app) {
                throw "Missing or incorrect shortcut: $link"
            }
        }
    }

    [void][IO.Directory]::CreateDirectory($temp)
    try {
        New-WindowsInstaller -Executable $binary.FullName -Notices "$root/$($files[1])" -Output $setup -AppName $id
        # NSIS requires /D last and unquoted, even with spaces.
        Invoke-InstallerCheck $setup "/S /D=$install"
        Assert-InstalledFiles
        [IO.File]::WriteAllText("$install\user-file.txt", 'keep')
        # Make the previous EXE distinguishable so failed rollback cannot look successful.
        [IO.File]::AppendAllText($app, 'previous')
        $previous = (Get-FileHash -LiteralPath $app).Hash
        $lock = [IO.File]::Open("$install\$($files[1])", 'Open', 'Read', 'Read')
        try {
            Invoke-InstallerCheck $setup '/S' 1
            if ((Get-FileHash -LiteralPath $app).Hash -ne $previous) { throw 'Rollback failed.' }
        } finally { $lock.Dispose() }
        # Simulate upgrading from a release that only installed a Start menu shortcut.
        Remove-Item -LiteralPath $desktopLink
        Invoke-InstallerCheck $setup '/S'
        Assert-InstalledFiles
    } finally {
        if ((Test-Path -LiteralPath $uninstall) -and (Test-Path -LiteralPath $key) -and
            (Get-ItemProperty -LiteralPath $key).InstallLocation -eq ('"' + $install + '"')) {
            Invoke-InstallerCheck $uninstall '/S'
            # NSIS copies itself before removing the installed uninstaller.
            for ($i = 0; $i -lt 100 -and (Test-Path -LiteralPath $uninstall); $i++) {
                Start-Sleep -Milliseconds 100
            }
        }
        if (Test-Path -LiteralPath $setup) { Remove-Item -LiteralPath $setup }
    }
    foreach ($path in $key, $location, $menuLink, $desktopLink, $app, $uninstall, "$install/$($files[1])") {
        if (Test-Path -LiteralPath $path) { throw "Uninstall left behind $path" }
    }
    if ([IO.File]::ReadAllText("$install\user-file.txt") -ne 'keep') { throw 'Personal data changed.' }
    Remove-Item -LiteralPath "$install\user-file.txt"
    [IO.Directory]::Delete($install, $false)
    [IO.Directory]::Delete($temp, $false)
    Write-Host "Verified $($manifest.version) checksums, install, shortcuts, rollback, upgrade and uninstall."
}

if ($PSCmdlet.ParameterSetName -eq 'Verify') {
    if ($env:OS -ne 'Windows_NT') { throw 'These checks require Windows.' }
    Test-WindowsRelease -ReleaseDirectory $Verify
    return
}

$stamp = $BuildTime.ToString('yyMMddHH', [Globalization.CultureInfo]::InvariantCulture)
$version = "1.0.0.$stamp"
$root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputRoot)
$output = Join-Path $root $version
if ($DryRun) {
    [pscustomobject]@{
        Version = $version
        BuildTime = $BuildTime.ToString('o')
        OutputDirectory = $output
        Bundle = if ($NoBundle) { 'none' } else { 'nsis' }
    }
    return
}

if ($env:OS -ne 'Windows_NT') { throw 'Release builds require Windows.' }
$originalStamp = $env:REPOWING_BUILD_STAMP
$originalEncoding = [Console]::OutputEncoding
$work = $null
Push-Location -LiteralPath $PSScriptRoot
try {
    [Console]::OutputEncoding = $utf8
    $target = ((& rustc -vV) | Where-Object { $_ -match '^host: ' }) -replace '^host: ', ''
    if ($LASTEXITCODE -ne 0 -or $target -notmatch '^([\w]+)-pc-windows-msvc$') {
        throw "Expected a Windows MSVC toolchain, found $target."
    }
    $arch = $target.Split('-')[0]
    $stem = "repowing_${version}_$arch"
    if (Test-Path -LiteralPath $output) {
        $previous = Get-Content -Raw -LiteralPath "$output/release.json" -Encoding UTF8 | ConvertFrom-Json
        if ($previous.ui -ne 'gpui-kit' -or $previous.version -ne $version -or
            $previous.target -ne $target -or [bool]($previous.files.name -like '*-setup.exe') -eq [bool]$NoBundle) {
            throw 'The output already contains a different release. Choose a separate -OutputRoot.'
        }
    }
    $env:REPOWING_BUILD_STAMP = $stamp
    Write-Host "Building repowing $version ($target)"
    $build = & cargo build --locked --release -p repowing-ui --bin repowing-desktop --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed (exit code $LASTEXITCODE)." }
    $json = & cargo metadata --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed.' }
    $metadata = $json | ConvertFrom-Json
    # Read the actual artifact path, including when Cargo uses a target subdirectory.
    $artifacts = @($build | Where-Object { $_ -match '"executable":"[^"]+' } |
        ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'repowing-desktop' })
    if ($artifacts.Count -ne 1) { throw 'Expected one native executable.' }
    $exe = Get-Item -LiteralPath $artifacts[0].executable
    if ((Split-Path $exe.Directory.Parent.FullName -Leaf) -ne $target -and
        $exe.Directory.Parent.FullName -ne $metadata.target_directory) { throw "Expected a build for $target." }
    if ($exe.VersionInfo.FileVersion -ne $version) { throw 'Incorrect Windows file version.' }

    $files = @("$stem.exe", $noticesName)
    $staging = Join-Path $metadata.target_directory ("bundle-" + [guid]::NewGuid().ToString('N'))
    $work = [IO.Directory]::CreateDirectory($staging).FullName
    $noticesPath = Join-Path $work $noticesName
    $packageCount = Write-ThirdPartyNotices -Target $target -Metadata $metadata -Destination $noticesPath
    Copy-Item -LiteralPath $exe.FullName -Destination (Join-Path $work $files[0])
    if (!$NoBundle) {
        $files += "$stem-setup.exe"
        New-WindowsInstaller -Executable (Join-Path $work $files[0]) `
            -Notices $noticesPath -Output (Join-Path $work $files[2])
    }
    $manifest = [ordered]@{
        version = $version
        ui = 'gpui-kit'
        buildTime = $BuildTime.ToString('o')
        target = $target
        packages = $packageCount
        files = @($files | ForEach-Object {
            [ordered]@{ name = $_; sha256 = (Get-FileHash -LiteralPath (Join-Path $work $_) -Algorithm SHA256).Hash }
        })
    } | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText((Join-Path $work 'release.json'), $manifest, $utf8)
    [void][IO.Directory]::CreateDirectory($output)
    foreach ($name in ($files + 'release.json')) {
        Move-Item -LiteralPath (Join-Path $work $name) -Destination (Join-Path $output $name) -Force
    }
    Write-Host "Release ready: $output"
}
finally {
    $env:REPOWING_BUILD_STAMP = $originalStamp
    [Console]::OutputEncoding = $originalEncoding
    Pop-Location
    if ($work) {
        foreach ($name in ($files + 'release.json')) {
            [IO.File]::Delete((Join-Path $work $name))
        }
        [IO.Directory]::Delete($work, $false)
    }
}
