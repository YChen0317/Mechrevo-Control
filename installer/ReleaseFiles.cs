using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public static class ReleaseFiles
{
    [DllImport("ktmw32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle CreateTransaction(IntPtr security, IntPtr id, int options,
        int isolation, int flags, int timeout, string description);
    [DllImport("ktmw32.dll", SetLastError = true)]
    private static extern bool CommitTransaction(SafeFileHandle transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool MoveFileTransacted(string from, string to, IntPtr progress, IntPtr data,
        int flags, SafeFileHandle transaction);

    public static void Publish(string[] from, string[] to)
    {
        if (from.Length != to.Length) throw new ArgumentException();
        using (var tx = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "Mechrevo release"))
        {
            if (tx.IsInvalid) throw new Win32Exception();
            for (int i = 0; i < from.Length; i++)
                if (!MoveFileTransacted(from[i], to[i], IntPtr.Zero, IntPtr.Zero, 1, tx))
                    throw new Win32Exception();
            if (!CommitTransaction(tx)) throw new Win32Exception();
        }
    }
}
