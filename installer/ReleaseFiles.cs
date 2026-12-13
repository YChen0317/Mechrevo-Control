using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Microsoft.Win32.SafeHandles;

public static class ReleaseFiles
{
    [DllImport("ktmw32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle CreateTransaction(IntPtr security, IntPtr id, int options,
        int isolation, int flags, int timeout, string description);
    [DllImport("ktmw32.dll", SetLastError = true)]
    private static extern bool CommitTransaction(SafeFileHandle transaction);
    [DllImport("ktmw32.dll", SetLastError = true)]
    private static extern bool RollbackTransaction(SafeFileHandle transaction);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle CreateFileTransacted(string path, uint access, FileShare share,
        IntPtr security, FileMode mode, uint attributes, IntPtr template, SafeFileHandle transaction,
        IntPtr miniVersion, IntPtr extended);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool MoveFileTransacted(string from, string to, IntPtr progress, IntPtr data,
        int flags, SafeFileHandle transaction);

    private static void Verify(SafeFileHandle tx, string path, string expected)
    {
        // Read the replacement visible to this transaction, not the old public file.
        using (var handle = CreateFileTransacted(path, 0x80000000, FileShare.Read, IntPtr.Zero,
            FileMode.Open, 0, IntPtr.Zero, tx, IntPtr.Zero, IntPtr.Zero))
        {
            if (handle.IsInvalid) throw new Win32Exception();
            using (var input = new FileStream(handle, FileAccess.Read))
            using (var sha = SHA256.Create())
            {
                string actual = BitConverter.ToString(sha.ComputeHash(input)).Replace("-", "");
                if (!string.Equals(actual, expected, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Pre-commit SHA-256 mismatch: " + path);
            }
        }
    }

    public static void Publish(string[] from, string[] to, string[] expected)
    {
        if (from.Length != 3 || to.Length != 3 || expected.Length != 3) throw new ArgumentException();
        using (var tx = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, "Mechrevo release"))
        {
            if (tx.IsInvalid) throw new Win32Exception();
            try
            {
                for (int i = 0; i < from.Length; i++)
                    if (!MoveFileTransacted(from[i], to[i], IntPtr.Zero, IntPtr.Zero, 1, tx))
                        throw new Win32Exception();
                for (int i = 0; i < to.Length; i++) Verify(tx, to[i], expected[i]);
                if (!CommitTransaction(tx)) throw new Win32Exception();
            }
            catch (Exception error)
            {
                if (!RollbackTransaction(tx))
                    throw new IOException("Release failed, rollback unconfirmed. Check all three packages. " +
                        new Win32Exception().Message, error);
                throw new IOException("Release transaction failed and rolled back. Original packages unchanged. " +
                    error.Message, error);
            }
        }
    }
}
