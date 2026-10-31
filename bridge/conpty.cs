// conpty.cs
// Host Windows ConPTY: proses terminal, input JSON, output JSON, dan job cleanup.
// Memakai Win32 melalui PowerShell 5.1; stdout adalah kanal protokol, bukan log bebas.

using System;
using System.IO;
using System.Text;
using System.Threading;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Web.Script.Serialization;
using Microsoft.Win32.SafeHandles;

public static class ProNesiaConPty {
    [StructLayout(LayoutKind.Sequential)] struct Coord { public short X, Y; public Coord(int x, int y) { X=(short)x; Y=(short)y; } }
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct StartupInfo {
        public int cb; public string reserved, desktop, title;
        public int x,y,xSize,ySize,xChars,yChars,fill,flags; public short show,reservedSize;
        public IntPtr reserved2,input,output,error;
    }
    [StructLayout(LayoutKind.Sequential)] struct StartupEx { public StartupInfo info; public IntPtr attributes; }
    [StructLayout(LayoutKind.Sequential)] struct ProcessInfo { public IntPtr process,thread; public int pid,tid; }
    [StructLayout(LayoutKind.Sequential)] struct JobBasic { public long processTime,jobTime; public uint flags; public UIntPtr minWorking,maxWorking; public uint activeProcesses; public UIntPtr affinity; public uint priority,scheduling; }
    [StructLayout(LayoutKind.Sequential)] struct JobIo { public ulong readOps,writeOps,otherOps,readBytes,writeBytes,otherBytes; }
    [StructLayout(LayoutKind.Sequential)] struct JobExtended { public JobBasic basic; public JobIo io; public UIntPtr processMemory,jobMemory,peakProcessMemory,peakJobMemory; }
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool CreatePipe(out IntPtr read, out IntPtr write, IntPtr security, int size);
    [DllImport("kernel32.dll")] static extern int CreatePseudoConsole(Coord size, IntPtr input, IntPtr output, uint flags, out IntPtr console);
    [DllImport("kernel32.dll")] static extern int ResizePseudoConsole(IntPtr console, Coord size);
    [DllImport("kernel32.dll")] static extern void ClosePseudoConsole(IntPtr console);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern IntPtr GetStdHandle(int which);
    [DllImport("kernel32.dll")] static extern bool SetStdHandle(int which, IntPtr handle);
    [DllImport("kernel32.dll")] static extern bool SetConsoleCtrlHandler(IntPtr handler,bool ignore);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool InitializeProcThreadAttributeList(IntPtr list, int count, int flags, ref IntPtr size);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool UpdateProcThreadAttribute(IntPtr list, uint flags, IntPtr attribute, IntPtr value, IntPtr size, IntPtr previous, IntPtr returned);
    [DllImport("kernel32.dll")] static extern void DeleteProcThreadAttributeList(IntPtr list);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool CreateProcessW(string application, StringBuilder command, IntPtr processAttributes, IntPtr threadAttributes, bool inherit, uint flags, IntPtr environment, string cwd, ref StartupEx startup, out ProcessInfo process);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr process, out uint code);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern IntPtr CreateJobObject(IntPtr attributes,string name);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetInformationJobObject(IntPtr job,int infoClass,ref JobExtended info,uint length);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
    [DllImport("kernel32.dll")] static extern uint ResumeThread(IntPtr thread);
    static readonly object outputLock = new object();
    static void Emit(object value) { lock(outputLock) { Console.WriteLine(new JavaScriptSerializer().Serialize(value)); Console.Out.Flush(); } }
    static void WinCheck(bool success) { if (!success) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error()); }

    public static int Run(string command, string cwd, int columns, int rows) {
        Console.InputEncoding = new UTF8Encoding(false); Console.OutputEncoding = new UTF8Encoding(false);
        IntPtr inputRead=IntPtr.Zero,inputWrite=IntPtr.Zero,outputRead=IntPtr.Zero,outputWrite=IntPtr.Zero,console=IntPtr.Zero,attributes=IntPtr.Zero,job=IntPtr.Zero;
        ProcessInfo process = new ProcessInfo(); FileStream writer=null,reader=null; Thread outputThread=null;
        try {
            // Background hosts can inherit the CTRL+C-ignore attribute; do not pass it to shells.
            SetConsoleCtrlHandler(IntPtr.Zero,false);
            WinCheck(CreatePipe(out inputRead,out inputWrite,IntPtr.Zero,0));
            WinCheck(CreatePipe(out outputRead,out outputWrite,IntPtr.Zero,0));
            int result=CreatePseudoConsole(new Coord(columns,rows),inputRead,outputWrite,0,out console);
            if(result!=0) Marshal.ThrowExceptionForHR(result);
            IntPtr size=IntPtr.Zero; InitializeProcThreadAttributeList(IntPtr.Zero,1,0,ref size);
            attributes=Marshal.AllocHGlobal(size); WinCheck(InitializeProcThreadAttributeList(attributes,1,0,ref size));
            WinCheck(UpdateProcThreadAttribute(attributes,0,new IntPtr(0x00020016),console,new IntPtr(IntPtr.Size),IntPtr.Zero,IntPtr.Zero));
            StartupEx startup=new StartupEx(); startup.info.cb=Marshal.SizeOf(typeof(StartupEx)); startup.attributes=attributes;
            job=CreateJobObject(IntPtr.Zero,null); WinCheck(job!=IntPtr.Zero);
            JobExtended limits=new JobExtended(); limits.basic.flags=0x00002000;
            WinCheck(SetInformationJobObject(job,9,ref limits,(uint)Marshal.SizeOf(typeof(JobExtended))));
            // Windows can otherwise copy this helper's redirected JSON pipes into the child,
            // bypassing ConPTY even with inheritHandles=false. Restore our pipes immediately.
            IntPtr savedInput=GetStdHandle(-10),savedOutput=GetStdHandle(-11),savedError=GetStdHandle(-12);
            try {
                SetStdHandle(-10,IntPtr.Zero); SetStdHandle(-11,IntPtr.Zero); SetStdHandle(-12,IntPtr.Zero);
                WinCheck(CreateProcessW(null,new StringBuilder(command),IntPtr.Zero,IntPtr.Zero,false,0x00080004,IntPtr.Zero,cwd,ref startup,out process));
            } finally { SetStdHandle(-10,savedInput); SetStdHandle(-11,savedOutput); SetStdHandle(-12,savedError); }
            try { WinCheck(AssignProcessToJobObject(job,process.process)); } catch { TerminateProcess(process.process,1); throw; }
            ResumeThread(process.thread);
            CloseHandle(inputRead); inputRead=IntPtr.Zero; CloseHandle(outputWrite); outputWrite=IntPtr.Zero;
            writer=new FileStream(new SafeFileHandle(inputWrite,true),FileAccess.Write,4096,false); inputWrite=IntPtr.Zero;
            reader=new FileStream(new SafeFileHandle(outputRead,true),FileAccess.Read,4096,false); outputRead=IntPtr.Zero;
            outputThread=new Thread(delegate() {
                try { byte[] bytes=new byte[8192]; int count; while((count=reader.Read(bytes,0,bytes.Length))>0) Emit(new { type="data", data=Convert.ToBase64String(bytes,0,count) }); }
                catch(IOException) { } catch(ObjectDisposedException) { }
            }); outputThread.IsBackground=true; outputThread.Start();
            Thread inputThread=new Thread(delegate() {
                try {
                    string line; var json=new JavaScriptSerializer();
                    while((line=Console.ReadLine())!=null) {
                        var message=json.Deserialize<Dictionary<string,object>>(line);
                        if(message.ContainsKey("input")) { byte[] bytes=Convert.FromBase64String((string)message["input"]); writer.Write(bytes,0,bytes.Length); writer.Flush(); }
                        if(message.ContainsKey("columns")) ResizePseudoConsole(console,new Coord(Convert.ToInt32(message["columns"]),Convert.ToInt32(message["rows"])));
                    }
                    // Closing the job terminates the shell and every CLI it launched.
                    IntPtr closingJob=Interlocked.Exchange(ref job,IntPtr.Zero);
                    if(closingJob!=IntPtr.Zero) CloseHandle(closingJob);
                } catch(Exception ex) { Emit(new { type="error", message=ex.Message }); }
            }); inputThread.IsBackground=true; inputThread.Start();
            Emit(new { type="ready", pid=process.pid });
            WaitForSingleObject(process.process,0xFFFFFFFF);
            uint exitCode; GetExitCodeProcess(process.process,out exitCode);
            ClosePseudoConsole(console); console=IntPtr.Zero;
            outputThread.Join(3000);
            Emit(new { type="exit", code=exitCode }); return (int)exitCode;
        } catch(Exception ex) { Emit(new { type="error", message=ex.Message }); return 1; }
        finally {
            if(console!=IntPtr.Zero) ClosePseudoConsole(console);
            if(writer!=null) writer.Dispose(); if(reader!=null) reader.Dispose();
            if(attributes!=IntPtr.Zero) { DeleteProcThreadAttributeList(attributes); Marshal.FreeHGlobal(attributes); }
            foreach(IntPtr handle in new IntPtr[] { inputRead,inputWrite,outputRead,outputWrite,process.thread,process.process,job }) if(handle!=IntPtr.Zero) CloseHandle(handle);
        }
    }
}
