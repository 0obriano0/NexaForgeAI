param([string]$ExePath)
$target = @(Get-Process -Name nexaforge-ai -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $ExePath })
if ($target.Count -ne 1) { throw 'Expected one test process' }
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class NexaTestWindow {
    public delegate bool Callback(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback cb, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder s,int len);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
    public static bool CloseHidden(uint pid) {
        bool closed=false;
        EnumWindows((h,p)=>{
            uint id;
            GetWindowThreadProcessId(h,out id);
            if (id==pid && !IsWindowVisible(h)) {
                var s=new StringBuilder(128);
                GetWindowText(h,s,128);
                if(s.ToString()=="NexaForge AI") closed=PostMessage(h,16,IntPtr.Zero,IntPtr.Zero);
            }
            return !closed;
        },IntPtr.Zero);
        return closed;
    }
}
'@
if (![NexaTestWindow]::CloseHidden($target[0].Id)) { throw 'No matching hidden test window' }
$target[0].WaitForExit(5000)
