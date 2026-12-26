// Build-time only. Stamp the final native image before it enters any manifest.
using System;
using System.IO;
using System.Text;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class NativeResources {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr BeginUpdateResource(string path, bool clear);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool UpdateResource(IntPtr h, IntPtr type, IntPtr id, ushort lang, byte[] data, uint length);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    static extern bool EndUpdateResource(IntPtr h, bool discard);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    static extern IntPtr LoadLibraryEx(string path, IntPtr file, uint flags);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    static extern IntPtr FindResource(IntPtr h, IntPtr name, IntPtr type);
    [DllImport("kernel32.dll")] static extern uint SizeofResource(IntPtr h, IntPtr info);
    [DllImport("kernel32.dll")] static extern IntPtr LoadResource(IntPtr h, IntPtr info);
    [DllImport("kernel32.dll")] static extern IntPtr LockResource(IntPtr loaded);
    [DllImport("kernel32.dll")] static extern bool FreeLibrary(IntPtr h);
    [DllImport("shell32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern uint ExtractIconEx(string path, int index, out IntPtr large, out IntPtr small, uint count);
    [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr h);

    static byte[] Block(string key, bool text, byte[] value, params byte[][] children) {
        using (var ms = new MemoryStream())
        using (var w = new BinaryWriter(ms)) {
            w.Write((ushort)0);
            w.Write((ushort)(text ? value.Length / 2 : value.Length));
            w.Write((ushort)(text ? 1 : 0));
            w.Write(Encoding.Unicode.GetBytes(key + "\0"));
            while (ms.Position % 4 != 0) w.Write((byte)0);
            w.Write(value);
            foreach (var b in children) {
                while (ms.Position % 4 != 0) w.Write((byte)0);
                w.Write(b);
            }
            ms.Position = 0;
            w.Write(checked((ushort)ms.Length));
            return ms.ToArray();
        }
    }
    static byte[] Field(string key, string s) {
        return Block(key, true, Encoding.Unicode.GetBytes(s + "\0"));
    }
    static byte[] VersionInfo(string path, string version) {
        Version v = new Version(version);
        uint hi = (uint)(v.Major << 16 | v.Minor), lo = (uint)(v.Build << 16);
        uint[] info = {0xFEEF04BD,0x10000,hi,lo,hi,lo,0x3F,0,0x40004,1,0,0,0};
        byte[] fixedInfo = new byte[info.Length * 4], empty = new byte[0];
        Buffer.BlockCopy(info, 0, fixedInfo, 0, fixedInfo.Length);
        byte[] table = Block("040904B0",true,empty,Field("FileVersion",version),Field("ProductVersion",version),
            Field("FileDescription",Path.GetFileNameWithoutExtension(path)),Field("OriginalFilename",Path.GetFileName(path)),
            Field("ProductName","Mechrevo Control"));
        return Block("VS_VERSION_INFO",false,fixedInfo,Block("StringFileInfo",true,empty,table),
            Block("VarFileInfo",true,empty,Block("Translation",false,new byte[]{9,4,176,4})));
    }
    static readonly int[] IconSizes = {16,24,32,48,64,128,256};
    static byte[] Emblem(int size) {
        using (var image = new Bitmap(size,size,PixelFormat.Format32bppArgb))
        using (var g = Graphics.FromImage(image))
        using (var ms = new MemoryStream())
        using (var plate = new GraphicsPath())
        using (var brush = new SolidBrush(Color.FromArgb(14,26,43)))
        using (var pen = new Pen(Color.FromArgb(56,189,248), size <= 24 ? 4f : 3.2f)) {
            g.Clear(Color.Transparent);
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.PixelOffsetMode = PixelOffsetMode.Half;
            g.ScaleTransform(size / 64f, size / 64f);
            // A 56 x 56 square, radius 14. The tray samples the same path.
            plate.AddArc(4,4,28,28,180,90);
            plate.AddArc(32,4,28,28,270,90);
            plate.AddArc(32,32,28,28,0,90);
            plate.AddArc(4,32,28,28,90,90);
            plate.CloseFigure();
            g.FillPath(brush,plate);
            g.DrawPath(pen,plate);
            pen.Width = size <= 24 ? 6.4f : 5.2f;
            pen.StartCap = pen.EndCap = LineCap.Round;
            pen.LineJoin = LineJoin.Round;
            g.DrawLines(pen,new[]{new PointF(15,47),new PointF(21.5f,19),new PointF(32,35.5f),
                new PointF(42.5f,19),new PointF(49,47)});
            image.Save(ms,ImageFormat.Png);
            return ms.ToArray();
        }
    }
    static void Put(IntPtr h, int type, int id, byte[] data) {
        if (!UpdateResource(h,(IntPtr)type,(IntPtr)id,0x409,data,(uint)data.Length)) throw new Win32Exception();
    }
    static void Icons(IntPtr h) {
        using (var ms = new MemoryStream())
        using (var w = new BinaryWriter(ms)) {
            w.Write((ushort)0);
            w.Write((ushort)1);
            w.Write((ushort)IconSizes.Length);
            for (int i=0; i<IconSizes.Length; i++) {
                byte[] png=Emblem(IconSizes[i]);
                Put(h,3,i+1,png); // RT_ICON
                byte dim=(byte)(IconSizes[i] % 256);
                w.Write(dim); w.Write(dim); w.Write((ushort)0);
                w.Write((ushort)1); w.Write((ushort)32);
                w.Write(png.Length); w.Write((ushort)(i+1));
            }
            Put(h,14,1,ms.ToArray()); // RT_GROUP_ICON, first group = shortcut index 0
        }
    }
    public static void Stamp(string path, string version, string manifest) {
        // Replace the linker's default manifest, including any other language copy.
        bool window = !String.IsNullOrEmpty(manifest);
        IntPtr h = BeginUpdateResource(path,window);
        if (h == IntPtr.Zero) throw new Win32Exception();
        try {
            Put(h,16,1,VersionInfo(path,version));
            if (window) {
                Icons(h);
                Put(h,24,1,File.ReadAllBytes(manifest));
            }
        } catch {
            EndUpdateResource(h,true);
            throw;
        }
        if (!EndUpdateResource(h,false)) throw new Win32Exception();
        if (window) VerifyWindow(path,manifest);
    }
    static byte[] Resource(IntPtr module, int type, int id = 1) {
        IntPtr info=FindResource(module,(IntPtr)id,(IntPtr)type);
        if (info==IntPtr.Zero) throw new Win32Exception();
        int count=checked((int)SizeofResource(module,info));
        IntPtr address=LockResource(LoadResource(module,info));
        if (address==IntPtr.Zero || count<=0) throw new InvalidDataException("Empty PE resource");
        byte[] bytes=new byte[count];
        Marshal.Copy(address,bytes,0,count);
        return bytes;
    }
    static void VerifyWindow(string path,string manifest) {
        IntPtr module=LoadLibraryEx(path,IntPtr.Zero,0x22);
        if (module==IntPtr.Zero) throw new Win32Exception();
        try {
            byte[] group=Resource(module,14);
            if (group.Length!=104 || BitConverter.ToUInt16(group,4)!=7)
                throw new InvalidDataException("Invalid icon group");
            for (int i=0; i<IconSizes.Length; i++) {
                int size=IconSizes[i], entry=6+14*i;
                byte[] png=Resource(module,3,BitConverter.ToUInt16(group,entry+12));
                if (group[entry]!=size%256 || group[entry+1]!=size%256 || BitConverter.ToInt32(group,entry+8)!=png.Length)
                    throw new InvalidDataException("Invalid icon entry at size " + size);
                using (var stream = new MemoryStream(png))
                using (var image = new Bitmap(stream)) {
                    if (image.Width!=size || image.Height!=size || image.GetPixel(0,0).A!=0 ||
                        image.GetPixel(size/2,size/4).ToArgb()!=Color.FromArgb(14,26,43).ToArgb() ||
                        (size>=64 && image.GetPixel(size/2,size*35/64).ToArgb()!=Color.FromArgb(56,189,248).ToArgb()))
                        throw new InvalidDataException("Invalid M emblem at size " + size);
                }
            }
            string xml=Encoding.UTF8.GetString(Resource(module,24));
            if (xml!=File.ReadAllText(manifest) || !xml.Contains("level=\"asInvoker\"") || !xml.Contains("PerMonitorV2"))
                throw new InvalidDataException("Missing asInvoker/PerMonitorV2 manifest");
        } finally { FreeLibrary(module); }
        IntPtr large,small;
        uint n=ExtractIconEx(path,0,out large,out small,1);
        try {
            if (n==0 || n==UInt32.MaxValue || large==IntPtr.Zero || small==IntPtr.Zero)
                throw new InvalidDataException("Shortcut icon 0 not found");
        } finally {
            if (large!=IntPtr.Zero) DestroyIcon(large);
            if (small!=IntPtr.Zero) DestroyIcon(small);
        }
    }
}
