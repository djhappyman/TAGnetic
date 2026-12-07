# Use byte streams throughout. A StreamReader can buffer the first executable or
# JSON-RPC bytes past the end of a bootstrap line.
$ErrorActionPreference = 'Stop'
$wireIn = [Console]::OpenStandardInput()
$wireOut = [Console]::OpenStandardOutput()
$ascii = [Text.Encoding]::ASCII
$managedNamePattern = '\Ahelper-[0-9a-f]{64}\.exe\z'

function Write-Control([string] $message) {
    $bytes = $ascii.GetBytes("TAGNETIC/1 $message`n")
    $wireOut.Write($bytes, 0, $bytes.Length)
    $wireOut.Flush()
}

function Stop-Launch([string] $code) {
    throw [InvalidOperationException]::new("TAGNETIC_BOOTSTRAP:$code")
}

function Read-Control {
    $line = [Text.StringBuilder]::new()
    while ($line.Length -lt 128) {
        $byte = $wireIn.ReadByte()
        if ($byte -eq 10) { return $line.ToString() }
        if ($byte -lt 32 -or $byte -gt 126) { Stop-Launch 'protocol' }
        [void] $line.Append([char] $byte)
    }
    Stop-Launch 'protocol'
}

function Get-PathKind([string] $path) {
    try {
        $attributes = [IO.File]::GetAttributes($path)
    } catch {
        $errorKind = $_.Exception.GetBaseException()
        if ($errorKind -is [IO.FileNotFoundException] -or $errorKind -is [IO.DirectoryNotFoundException]) {
            return 'missing'
        }
        throw
    }
    if ($attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) { Stop-Launch 'directory' }
    if ($attributes.HasFlag([IO.FileAttributes]::Directory)) { return 'directory' }
    return 'file'
}

function Find-ExternalHelper {
    $application = Get-Command tagnetic-remote.exe -CommandType Application -All -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($application) { return $application.Source }
}

function Read-ActiveHelper {
    $kind = Get-PathKind $pointerPath
    if ($kind -eq 'missing') { return }
    if ($kind -ne 'file') { Stop-Launch 'directory' }
    $pointer = [IO.File]::OpenRead($pointerPath)
    try {
        if ($pointer.Length -ne 75) { Stop-Launch 'directory' }
        $bytes = [byte[]]::new(75)
        for ($offset = 0; $offset -lt $bytes.Length; $offset += $count) {
            $count = $pointer.Read($bytes, $offset, $bytes.Length - $offset)
            if ($count -eq 0) { Stop-Launch 'directory' }
        }
    } finally {
        $pointer.Dispose()
    }
    $name = $ascii.GetString($bytes)
    if (-not [Regex]::IsMatch($name, $managedNamePattern)) { Stop-Launch 'directory' }
    $path = [IO.Path]::Combine($installDir, $name)
    $kind = Get-PathKind $path
    if ($kind -eq 'file') { return $path }
    if ($kind -ne 'missing') { Stop-Launch 'directory' }
}

function Get-Digest([string] $path) {
    $stream = [IO.File]::OpenRead($path)
    try {
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
        } finally {
            $sha.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
}

function Save-Upload([string] $path, [int] $size) {
    $stream = [IO.File]::Open($path, [IO.FileMode]::CreateNew)
    try {
        $buffer = [byte[]]::new(65536)
        $remaining = $size
        while ($remaining -gt 0) {
            $count = $wireIn.Read($buffer, 0, [Math]::Min($buffer.Length, $remaining))
            if ($count -eq 0) { Stop-Launch 'transfer' }
            $stream.Write($buffer, 0, $count)
            $remaining -= $count
        }
    } finally {
        $stream.Dispose()
    }
}

function Invoke-HelperProbe([string] $path, [string] $arguments, [string] $request) {
    $launch = [Diagnostics.ProcessStartInfo]::new($path, $arguments)
    $launch.UseShellExecute = $false
    $launch.RedirectStandardInput = $true
    $launch.RedirectStandardOutput = $true
    $launch.RedirectStandardError = $true
    $launch.StandardOutputEncoding = [Text.Encoding]::UTF8
    $process = [Diagnostics.Process]::Start($launch)
    try {
        $reply = $process.StandardOutput.ReadLineAsync()
        $childInput = $process.StandardInput.BaseStream
        if ($request) {
            $bytes = $ascii.GetBytes("$request`n")
            $childInput.Write($bytes, 0, $bytes.Length)
        }
        $childInput.Close()
        if (-not $reply.Wait(5000) -or -not $process.WaitForExit(1000) -or $process.ExitCode -ne 0) {
            return
        }
        return $reply.Result
    } finally {
        if (-not $process.HasExited) { $process.Kill() }
        $process.Dispose()
    }
}

function Get-HelperVersion([string] $path) {
    if (-not $path) { return 'unknown' }
    try {
        $answer = Invoke-HelperProbe $path 'version' ''
        $parsed = $null
        if ($answer -cmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z' -and [Version]::TryParse($answer, [ref] $parsed)) {
            return $answer
        }
    } catch { }
    return 'unknown'
}

function Assert-HelperHealth([string] $path, [string] $version) {
    $request = '{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocol":1}}'
    $answer = Invoke-HelperProbe $path 'serve --managed --probe' $request
    if (-not $answer -or $answer.Length -gt 1048576) { Stop-Launch 'health' }
    $hello = ConvertFrom-Json -InputObject $answer
    if ($hello.jsonrpc -cne '2.0' -or $hello.id -ne 1 -or $hello.result.protocol -ne 1 -or
        $hello.result.version -cne $version -or -not $hello.result.roots -or
        'browse' -cnotin $hello.result.capabilities -or 'scan' -cnotin $hello.result.capabilities) {
        Stop-Launch 'health'
    }
}

function Clear-OldCopies([string] $keep) {
    foreach ($path in [IO.Directory]::EnumerateFiles($installDir, 'helper-*.exe')) {
        if ($path -eq $keep -or -not [Regex]::IsMatch([IO.Path]::GetFileName($path), $managedNamePattern)) {
            continue
        }
        # Windows can keep an old image mapped until its existing session exits.
        # Leave that immutable copy eligible for cleanup at the next management action.
        try {
            if ((Get-PathKind $path) -eq 'file') { [IO.File]::Delete($path) }
        } catch { }
    }
}

$exitCode = 1
$stage = 'home'
$temporary = $null
$pointerTemp = $null
$lock = $null
try {
    $profileDirectory = [Environment]::GetFolderPath([Environment+SpecialFolder]::UserProfile)
    if (-not [IO.Path]::IsPathRooted($profileDirectory)) { Stop-Launch 'home' }
    $profileInfo = [IO.DirectoryInfo]::new($profileDirectory)
    if ($null -eq $profileInfo.Parent) { Stop-Launch 'home' }
    for ($directory = $profileInfo; $null -ne $directory; $directory = $directory.Parent) {
        if ((Get-PathKind $directory.FullName) -ne 'directory') { Stop-Launch 'home' }
    }

    $stage = 'directory'
    $installDir = [IO.Path]::Combine($profileInfo.FullName, '.tagnetic-remote')
    $pointerPath = [IO.Path]::Combine($installDir, 'current')
    $dirKind = Get-PathKind $installDir
    if ($dirKind -eq 'file') { Stop-Launch 'directory' }
    $helper = Read-ActiveHelper
    $scope = 'missing'
    if ($helper) {
        $scope = 'managed'
    } else {
        $helper = Find-ExternalHelper
        if ($helper) { $scope = 'external' }
    }

    $stage = 'platform'
    $arch = $env:PROCESSOR_ARCHITEW6432
    if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
    if ($arch -notin @('AMD64', 'ARM64', 'x86')) { Stop-Launch 'platform' }
    $installedVersion = Get-HelperVersion $helper
    Write-Control "SERVER Windows $arch $scope $installedVersion"

    $stage = 'protocol'
    $action = Read-Control
    if ($action -ceq 'remove' -or $action -ceq 'install') {
        $stage = if ($action -ceq 'remove') { 'remove' } else { 'directory' }
        if ($action -ceq 'install') { [void] [IO.Directory]::CreateDirectory($installDir) }
        if ((Get-PathKind $installDir) -eq 'directory') {
            $lockPath = [IO.Path]::Combine($installDir, '.management')
            if ((Get-PathKind $lockPath) -eq 'directory') { Stop-Launch 'directory' }
            $lock = [IO.FileStream]::new($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite,
                [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
        }
    }

    switch -CaseSensitive ($action) {
        'run' {
            if (-not $helper) { Stop-Launch 'missing' }
        }
        'remove' {
            if ($lock) {
                $current = Read-ActiveHelper
                if ($current) {
                    [IO.File]::Delete($current)
                    $scope = 'managed'
                }
                [IO.File]::Delete($pointerPath)
                Clear-OldCopies ''
            }
            Write-Control "REMOVED $scope"
            $exitCode = 0
        }
        'install' {
            $stage = 'transfer'
            $header = (Read-Control).Split(' ')
            $size = 0
            if ($header.Length -ne 3 -or $header[0] -cnotmatch '\A[0-9]{1,8}\z' -or
                -not [int]::TryParse($header[0], [ref] $size) -or $size -le 0 -or $size -gt 67108864 -or
                $header[1] -cnotmatch '\A[0-9a-f]{64}\z' -or $header[2] -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') {
                Stop-Launch 'transfer'
            }
            $digest = $header[1]
            $version = $header[2]
            $id = [Guid]::NewGuid().ToString('N')
            $temporary = [IO.Path]::Combine($installDir, ".upload-$id.exe")
            Save-Upload $temporary $size
            Write-Control 'VERIFYING'

            $stage = 'integrity'
            if ((Get-Digest $temporary) -cne $digest) { Stop-Launch 'integrity' }
            if ((Get-HelperVersion $temporary) -cne $version) { Stop-Launch 'incompatible' }
            $stage = 'health'
            Assert-HelperHealth $temporary $version

            # The SERVER line preceded the lock. Check the helper the next
            # connection would use, including an external upgrade since then.
            $current = Read-ActiveHelper
            if (-not $current) { $current = Find-ExternalHelper }
            $currentVersion = Get-HelperVersion $current
            if ($currentVersion -cne 'unknown' -and [Version]$currentVersion -gt [Version]$version) {
                Stop-Launch 'newer'
            }

            $stage = 'install'
            # An in-use Windows executable cannot be replaced. Publish a verified
            # copy by atomically switching the small marker on the same volume.
            $name = "helper-$digest.exe"
            $helper = [IO.Path]::Combine($installDir, $name)
            $kind = Get-PathKind $helper
            if ($kind -eq 'missing') {
                [IO.File]::Move($temporary, $helper)
                $temporary = $null
            } elseif ($kind -ne 'file' -or (Get-Digest $helper) -cne $digest) {
                Stop-Launch 'integrity'
            }

            $pointerTemp = [IO.Path]::Combine($installDir, ".current-$id")
            [IO.File]::WriteAllText($pointerTemp, $name, $ascii)
            $kind = Get-PathKind $pointerPath
            if ($kind -eq 'file') {
                [IO.File]::Replace($pointerTemp, $pointerPath, [NullString]::Value)
            } elseif ($kind -eq 'missing') {
                [IO.File]::Move($pointerTemp, $pointerPath)
            } else {
                Stop-Launch 'directory'
            }
            $pointerTemp = $null
            Clear-OldCopies $helper
            $scope = 'managed'
        }
        default { Stop-Launch 'protocol' }
    }

    if ($action -cne 'remove') {
        if ($lock) {
            $lock.Dispose()
            $lock = $null
        }
        Write-Control "READY $scope"
        $stage = 'start'
        $arguments = if ($scope -eq 'managed') { 'serve --managed' } else { 'serve' }
        $launch = [Diagnostics.ProcessStartInfo]::new($helper, $arguments)
        $launch.UseShellExecute = $false
        # Let the child inherit the SSH process's OS streams directly, bypassing
        # PowerShell's native-command encoding and object pipeline.
        $process = [Diagnostics.Process]::Start($launch)
        try {
            $process.WaitForExit()
            $exitCode = $process.ExitCode
        } finally {
            $process.Dispose()
        }
    }
} catch {
    $failure = $_.Exception.GetBaseException().Message
    if ($failure -match '\ATAGNETIC_BOOTSTRAP:([a-z]+)\z') { $stage = $Matches[1] }
    if ($stage -ceq 'start') {
        [Console]::Error.WriteLine('tagnetic-remote: could not start the executable')
    } else {
        Write-Control "ERROR $stage"
    }
} finally {
    foreach ($path in @($temporary, $pointerTemp)) {
        if ($path) {
            try { [IO.File]::Delete($path) } catch { }
        }
    }
    if ($lock) { $lock.Dispose() }
}
exit $exitCode
