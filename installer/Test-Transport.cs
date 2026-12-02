using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using Mechrevo.Installer;

public static class InstallerTransportTests
{
    public static void Probe(string scenario)
    {
        string name = "MechrevoInstallerTest-" + Guid.NewGuid().ToString("N");
        bool disable = scenario == "restore";
        using (var server = new NamedPipeServerStream(name, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous))
        {
            Task peer = Task.Run(delegate {
                server.WaitForConnection();
                var json = new JavaScriptSerializer();
                var encoding = new UTF8Encoding(false, true);
                var reader = new StreamReader(server, encoding, false, 1024, true);
                var query = json.Deserialize<Dictionary<string,object>>(reader.ReadLine());
                if (!object.Equals(query["v"], 1) || !object.Equals(query["method"], disable ? "setDailySmooth" : "getSnapshot")
                    || (disable ? !object.Equals(query["enabled"], false) : query.ContainsKey("enabled")))
                    throw new InvalidDataException("Unexpected request");
                if (scenario == "timeout") return;
                byte[] reply = encoding.GetBytes(json.Serialize(new { v=1, requestId=scenario == "wrongId" ? "wrong" : query["requestId"],
                    result=new { serviceVersion="1.0.0", dailySmooth=false } }) + "\n");
                server.Write(reply, 0, reply.Length);
            });
            try {
                string data = Transport.Request(name, disable, scenario == "timeout" ? 600 : 3500);
                if (scenario == "timeout" || scenario == "wrongId" || !data.Contains("1.0.0"))
                    throw new InvalidOperationException("Unexpected response");
            } catch (TimeoutException) {
                if (scenario != "timeout") throw;
            } catch (IOException) {
                if (scenario != "wrongId") throw;
            } finally {
                if (!peer.Wait(4000)) throw new TimeoutException("Mock server timed out");
            }
        }
    }
}
