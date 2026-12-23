# Sends the messages of a Windows sign-out to every top-level window of the
# programs with the path <Program>, hidden ones included, for the smoke suite,
# and fails if there is no window or if a program does not end by itself. The
# caller checks its exit status. Usage: end-session.ps1 <Program>
param([Parameter(Mandatory)][string]$Program)
$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class Session {
    delegate bool Visit(IntPtr window, IntPtr parameter);
    [DllImport("user32.dll")]
    static extern bool EnumWindows(Visit visit, IntPtr parameter);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW")]
    static extern IntPtr Send(IntPtr window, uint message, UIntPtr wide, IntPtr parameter,
        uint flags, uint milliseconds, out UIntPtr result);

    const uint QueryEndSession = 0x0011;
    const uint EndSession = 0x0016;

    // Returns how many windows got the messages. PowerShell cannot call a
    // method with the name End.
    public static int SignOut(uint process) {
        var windows = new List<IntPtr>();
        EnumWindows((window, _) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == process) { windows.Add(window); }
            return true;
        }, IntPtr.Zero);
        UIntPtr result;
        foreach (var window in windows) {
            Send(window, QueryEndSession, UIntPtr.Zero, IntPtr.Zero, 0, 5000, out result);
        }
        foreach (var window in windows) {
            Send(window, EndSession, (UIntPtr)1, IntPtr.Zero, 0, 10000, out result);
        }
        return windows.Count;
    }
}
'@

$path = (Resolve-Path -LiteralPath $Program).Path
$found = 0
foreach ($process in Get-Process) {
    if ($process.Path -eq $path) {
        $found += [Session]::SignOut($process.Id)
        if (-not $process.WaitForExit(10000)) {
            Stop-Process -InputObject $process -Force -ErrorAction SilentlyContinue
            throw "$path goes on after the end of the session"
        }
    }
}
if ($found -eq 0) { throw "no window of $path" }
Write-Output "smoke: ended the session for $found windows"
