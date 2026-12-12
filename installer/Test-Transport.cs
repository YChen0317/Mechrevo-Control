using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using Mechrevo.Installer;

public static class InstallerTransportTests
{
    private sealed class BudgetStream : MemoryStream
    {
        public readonly Stopwatch Clock = new Stopwatch();
        public int Writes, Reads;
        public int ExpireAfter;

        private void CompleteCall()
        {
            if (Writes + Reads > ExpireAfter) throw new InvalidDataException("I/O started after deadline");
            if (Writes + Reads == ExpireAfter) {
                Clock.Start();
                SpinWait.SpinUntil(delegate { return Clock.ElapsedMilliseconds >= 1; });
                Clock.Stop();
            }
        }

        public override Task WriteAsync(byte[] buffer, int offset, int count, CancellationToken token)
        {
            Writes++;
            CompleteCall();
            return Task.FromResult(0);
        }

        public override Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken token)
        {
            Reads++;
            CompleteCall();
            buffer[offset] = (byte)'{'; // partial reply requires another read
            return Task.FromResult(1);
        }
    }

    public static void ExpiredBudget(int writes, int reads)
    {
        using (var pipe = new BudgetStream { ExpireAfter = writes + reads }) {
            try { Transport.Exchange(pipe, true, pipe.Clock, writes == 0 ? 0 : 1); }
            catch (TimeoutException) {
                if (pipe.Writes != writes || pipe.Reads != reads) throw new InvalidDataException("Wrong I/O count");
                return;
            }
            throw new InvalidDataException("Expired budget accepted");
        }
    }

    private static object ReadRequestId(Stream server, bool disable)
    {
        using (var reader = new StreamReader(server, new UTF8Encoding(false, true), false, 1024, true)) {
            var query = new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(reader.ReadLine());
            if (!object.Equals(query["v"], 1) || !object.Equals(query["method"], disable ? "setDailySmooth" : "getSnapshot")
                || (disable ? !object.Equals(query["enabled"], false) : query.ContainsKey("enabled")))
                throw new InvalidDataException("Unexpected request");
            return query["requestId"];
        }
    }

    private static void WriteReply(Stream server, object reply)
    {
        byte[] bytes = Encoding.UTF8.GetBytes(new JavaScriptSerializer().Serialize(reply) + "\n");
        server.Write(bytes, 0, bytes.Length);
    }

    public static void ErrorResponse(string scenario)
    {
        bool disable = scenario == "writeBusy";
        bool busyTimeout = scenario == "busyTimeout";
        bool busyThenReady = scenario == "busyThenReady";
        string code = scenario == "accessDenied" ? "AccessDenied" : "Busy";
        string message = busyThenReady ? "Busy" : "Service detail";
        int timeout = busyTimeout ? 850 : 3500;
        string name = "MechrevoInstallerTest-" + Guid.NewGuid().ToString("N");
        var clock = new Stopwatch();
        var client = Task.Run(delegate {
            clock.Start();
            try { return Transport.Request(name, disable, timeout); }
            finally { clock.Stop(); }
        });
        int requests = 0;
        while (!client.IsCompleted) {
            using (var server = new NamedPipeServerStream(name, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous)) {
                var accept = server.BeginWaitForConnection(null, null);
                int signaled = WaitHandle.WaitAny(new[] { accept.AsyncWaitHandle, ((IAsyncResult)client).AsyncWaitHandle }, timeout + 2000);
                if (signaled == 1) break;
                if (signaled == WaitHandle.WaitTimeout || clock.ElapsedMilliseconds > timeout + 2000)
                    throw new InvalidDataException("Client exceeded the test deadline");
                server.EndWaitForConnection(accept);
                object id = ReadRequestId(server, disable);
                requests++;
                if (requests == 1 || busyTimeout)
                    WriteReply(server, new { v=1, requestId=id, error=new { code=code, message=message } });
                else
                    WriteReply(server, new { v=1, requestId=id, result=new { serviceVersion="1.0.0" } });
            }
        }
        try {
            string result = client.GetAwaiter().GetResult();
            if (!busyThenReady || requests != 2 || result != "{\"serviceVersion\":\"1.0.0\"}")
                throw new InvalidDataException("Unexpected success or request count: " + requests);
        } catch (IOException ex) {
            if (!(disable || scenario == "accessDenied") || requests != 1
                || !ex.Message.Contains(code) || !ex.Message.Contains(message)) throw;
        } catch (TimeoutException) {
            if (!busyTimeout || requests < 2 || clock.ElapsedMilliseconds < timeout || clock.ElapsedMilliseconds > timeout + 500)
                throw;
        }
    }

    public static void Probe(string scenario)
    {
        string name = "MechrevoInstallerTest-" + Guid.NewGuid().ToString("N");
        bool disable = scenario == "restore";
        if (scenario == "transient") {
            int attempts = 0;
            int last = 3501;
            Transport.Connect(delegate(int remaining) {
                if (remaining >= last) throw new InvalidDataException("Connection budget restarted");
                last = remaining;
                if (++attempts == 1) throw new FileNotFoundException();
                if (attempts == 2) throw new IOException("Pipe busy", unchecked((int)0x800700e7));
            }, Stopwatch.StartNew(), 3500);
            if (attempts != 3) throw new InvalidDataException("Missing connection retry");
            return;
        }
        if (scenario == "absent") {
            var clock = Stopwatch.StartNew();
            try { Transport.Request(name, false, 400); }
            catch (TimeoutException) {
                if (clock.ElapsedMilliseconds > 2500) throw new InvalidDataException("Connect exceeded its budget");
                return;
            }
            throw new InvalidDataException("Absent endpoint accepted");
        }
        Task peer = Task.Run(delegate {
            if (scenario == "delayed") Thread.Sleep(350);
            using (var server = new NamedPipeServerStream(name, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous)) {
                server.WaitForConnection();
                object id = ReadRequestId(server, disable);
                if (scenario == "timeout") { Thread.Sleep(1200); return; }
                if (scenario == "disconnect") return;
                WriteReply(server, new { v=1, requestId=scenario == "wrongId" ? "wrong" : id,
                    result=new { serviceVersion="1.0.0", dailySmooth=false } });
            }
        });
        try {
            string data = Transport.Request(name, disable, scenario == "timeout" ? 600 : 3500);
            if (scenario == "timeout" || scenario == "wrongId" || scenario == "disconnect" || !data.Contains("1.0.0"))
                throw new InvalidOperationException("Unexpected response");
        } catch (TimeoutException) {
            if (scenario != "timeout") throw;
        } catch (IOException) {
            if (scenario != "wrongId" && scenario != "disconnect") throw;
        } finally {
            if (!peer.Wait(4000)) throw new TimeoutException("Mock server timed out");
        }
    }
}
