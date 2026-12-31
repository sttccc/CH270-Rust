// The Rust parent owns all UI. This process only reads one session header,
// runs one serialized control loop, restores the board and reports its result.
using System;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32;

internal sealed class IntegratedFan
{
    private volatile bool interrupted;

    internal static int Open(bool demo)
    {
        var pipe=new CurvePipe(1024);
        var session=new IntegratedFan();
        return Serve(demo,pipe.Exchange,plans=>session.Run(demo,plans,pipe.Exchange));
    }

    internal static int Serve(bool demo,Func<string,string> exchange,Func<ManualTarget[],ProbeResult> run)
    {
        ProbeResult result;
        try
        {
            var profiles=new ManualProfiles(demo,exchange(null),true);
            if(!profiles.Login) throw new InvalidDataException("缺少集成调速启动请求。");
            result=run(profiles.Lines.Select(line=>line.Target).ToArray());
        }
        catch(Exception e) { result=new ProbeResult(false,e.Message); }

        // A failure before direct has no end/idle exchange. Both cases reach
        // this final frame after hardware and mutex ownership have ended.
        try
        {
            string text=result.Summary;
            if(String.IsNullOrWhiteSpace(text)) text=result.Ok ? "调速已停止。" : "调速异常。";
            if(text.Length>960) text=text.Substring(0,956)+"…";
            string detail=Convert.ToBase64String(Encoding.UTF8.GetBytes(text));
            string reply=exchange("result "+(result.Ok ? "ok " : "error ")+detail);
            return reply=="bye" && result.Ok ? 0 : 1;
        }
        catch(Exception) { return 1; }
    }

    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")]
    private static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("user32.dll", ExactSpelling=true)]
    private static extern bool GetUserObjectInformationW(IntPtr obj,int index,out int value,uint size,out uint needed);
    private static bool OnInputDesktop()
    {
        // The desktop might already be locked before notifications start.
        const int UOI_IO=6;
        IntPtr desktop=GetThreadDesktop(GetCurrentThreadId());
        int input;
        uint needed;
        return desktop!=IntPtr.Zero &&
            GetUserObjectInformationW(desktop,UOI_IO,out input,sizeof(int),out needed) && input!=0;
    }

    private void SessionChanged(object sender,SessionSwitchEventArgs e) { interrupted=true; }
    private void SessionEnding(object sender,SessionEndingEventArgs e) { interrupted=true; }
    private void PowerChanged(object sender,PowerModeChangedEventArgs e)
    {
        if(e.Mode!=PowerModes.StatusChange) interrupted=true;
    }

    private ProbeResult Run(bool demo,ManualTarget[] initial,Func<string,string> exchange)
    {
        if(!demo && (!Environment.UserInteractive || !ProbeBoard.Admin()))
            throw new InvalidOperationException("调速需要在已登录的桌面以管理员身份运行。");
        bool created;
        using(var gate=new Mutex(true,demo ? @"Local\CH270.FanDemo" : @"Global\CH270.MS7E92.SingleFan",out created))
        {
            if(!created) throw new InvalidOperationException("已有风扇调速会话，请先停止并恢复。");
            try
            {
                if(!demo)
                {
                    SystemEvents.SessionSwitch+=SessionChanged;
                    SystemEvents.SessionEnding+=SessionEnding;
                    SystemEvents.PowerModeChanged+=PowerChanged;
                    if(!OnInputDesktop() || interrupted)
                        throw new InvalidOperationException("桌面已锁定或会话中断，未接管风扇。");
                }
                using(var engine=new ManualEngine((mask,package)=>demo ? (ManualBank)new ManualDemo(mask)
                    : new ProbeBoard.ManualHardware(mask,package),exchange,demo,true))
                {
                    var result=engine.RunDirect(initial,()=>interrupted,delegate{});
                    if(interrupted && result.Ok)
                        return new ProbeResult(true,"会话或电源状态改变，已停止调速。\r\n"+result.Summary);
                    return result;
                }
            }
            finally
            {
                gate.ReleaseMutex();
                if(!demo)
                {
                    SystemEvents.SessionSwitch-=SessionChanged;
                    SystemEvents.SessionEnding-=SessionEnding;
                    SystemEvents.PowerModeChanged-=PowerChanged;
                }
            }
        }
    }
}
