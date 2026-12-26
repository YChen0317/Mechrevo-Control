using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using Microsoft.Win32.SafeHandles;

public static class ReleaseFiles
{
    public static uint ComputeCrc32(Stream input)
    {
        uint crc = 0xFFFFFFFFu;
        byte[] buffer = new byte[8192];
        int read;
        while ((read = input.Read(buffer, 0, buffer.Length)) > 0)
        {
            for (int i = 0; i < read; i++)
            {
                crc ^= buffer[i];
                for (int b = 0; b < 8; b++)
                    crc = (crc & 1u) != 0u ? (crc >> 1) ^ 0xEDB88320u : (crc >> 1);
            }
        }
        return ~crc;
    }

    public static Dictionary<string, uint> ReadZipCentralDirectoryCrcs(string zipPath)
    {
        byte[] data = File.ReadAllBytes(zipPath);
        int minEocd = Math.Max(0, data.Length - 65557);
        int eocd = -1;
        for (int i = data.Length - 22; i >= minEocd; i--)
        {
            if (BitConverter.ToUInt32(data, i) == 0x06054B50u)
            {
                eocd = i;
                break;
            }
        }
        if (eocd < 0) throw new InvalidDataException("Missing ZIP EOCD record: " + zipPath);
        int count = BitConverter.ToUInt16(data, eocd + 10);
        uint cdSize = BitConverter.ToUInt32(data, eocd + 12);
        uint cdOffset = BitConverter.ToUInt32(data, eocd + 16);
        if ((long)cdOffset + (long)cdSize > eocd)
            throw new InvalidDataException("Invalid ZIP central directory bounds: " + zipPath);
        var map = new Dictionary<string, uint>(StringComparer.Ordinal);
        int pos = (int)cdOffset;
        int end = pos + (int)cdSize;
        for (int idx = 0; idx < count; idx++)
        {
            if (pos + 46 > end || BitConverter.ToUInt32(data, pos) != 0x02014B50u)
                throw new InvalidDataException("Invalid ZIP central directory header: " + zipPath);
            uint crc = BitConverter.ToUInt32(data, pos + 16);
            int nameLen = BitConverter.ToUInt16(data, pos + 28);
            int extraLen = BitConverter.ToUInt16(data, pos + 30);
            int commentLen = BitConverter.ToUInt16(data, pos + 32);
            if (pos + 46 + nameLen + extraLen + commentLen > end)
                throw new InvalidDataException("Truncated ZIP central directory entry: " + zipPath);
            string name = Encoding.UTF8.GetString(data, pos + 46, nameLen).Replace('\\', '/');
            if (map.ContainsKey(name))
                throw new InvalidDataException("Duplicate ZIP central directory entry: " + name);
            map[name] = crc;
            pos += 46 + nameLen + extraLen + commentLen;
        }
        return map;
    }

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
        if (from.Length != 4 || to.Length != from.Length || expected.Length != from.Length) throw new ArgumentException();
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
                    throw new IOException("Release failed, rollback unconfirmed. Check all four packages. " +
                        new Win32Exception().Message, error);
                throw new IOException("Release transaction failed and rolled back. Original packages unchanged. " +
                    error.Message, error);
            }
        }
    }
}
