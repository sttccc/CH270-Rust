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
    private readonly object wake = new object();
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
        bool entered=false;
        try
        {
            var profiles=new ManualProfiles(demo,exchange(null),true);
            if(!profiles.Login) throw new InvalidDataException("缺少集成调速启动请求。");
            var plans=profiles.Lines.Select(line=>line.Target).ToArray();
            entered=true;
            result=run(plans);
        }
        catch(Exception e) { result=new ProbeResult(false,e.Message,entered ? FanRecovery.Uncertain : FanRecovery.Untouched); }

        // The parent must never infer recovery from localized text. Send the
        // final frame only after hardware and mutex ownership have ended.
        try
        {
            string text=result.Summary;
            if(String.IsNullOrWhiteSpace(text)) text=result.Ok ? "调速已停止。" : "调速异常。";
            if(text.Length>960) text=text.Substring(0,956)+"…";
            string detail=Convert.ToBase64String(Encoding.UTF8.GetBytes(text));
            string recovery=result.Recovery==FanRecovery.Untouched ? "untouched" :
                result.Recovery==FanRecovery.Restored ? "restored" : "uncertain";
            bool ok=result.Ok && result.Recovery!=FanRecovery.Uncertain;
            string reply=exchange("result "+(ok ? "ok " : "error ")+recovery+" "+detail);
            return reply=="bye" && ok ? 0 : 1;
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

    // One-shot session. The same lock guards the signal and the transition
    // to waiting, so even a lock/suspend immediately before Wait is observed.
    internal void Interrupt()
    {
        lock (wake)
        {
            interrupted=true;
            Monitor.PulseAll(wake);
        }
    }

    internal void WaitForInterrupt(int milliseconds)
    {
        lock (wake)
        {
            if (!interrupted) Monitor.Wait(wake,milliseconds);
        }
    }

    private void SessionChanged(object sender,SessionSwitchEventArgs e) { Interrupt(); }
    private void SessionEnding(object sender,SessionEndingEventArgs e) { Interrupt(); }
    private void PowerChanged(object sender,PowerModeChangedEventArgs e)
    {
        if(e.Mode!=PowerModes.StatusChange) Interrupt();
    }

    private ProbeResult Run(bool demo,ManualTarget[] initial,Func<string,string> exchange)
    {
        if(!demo && (!Environment.UserInteractive || !ProbeBoard.Admin()))
            return new ProbeResult(false,"调速需要在已登录的桌面以管理员身份运行。",FanRecovery.Untouched);
        bool created;
        using(var gate=new Mutex(true,demo ? @"Local\CH270.FanDemo" : @"Global\CH270.MS7E92.SingleFan",out created))
        {
            if(!created) return new ProbeResult(false,"已有风扇调速会话，请先停止并恢复。",FanRecovery.Untouched);
            try
            {
                if(!demo)
                {
                    SystemEvents.SessionSwitch+=SessionChanged;
                    SystemEvents.SessionEnding+=SessionEnding;
                    SystemEvents.PowerModeChanged+=PowerChanged;
                }
                // Keep one identity baseline across fresh LHM instances.
                // A restarted background process must invalidate this session.
                var msi=new MsiSession(true);
                using(var engine=new ManualEngine((mask,package)=>{
                    if(demo) return new ManualDemo(mask);
                    if(!OnInputDesktop() || interrupted)
                        throw new InvalidOperationException("桌面已锁定或会话中断，未接管风扇。");
                    return new ProbeBoard.ManualHardware(mask,package,msi);
                },exchange,demo,true,WaitForInterrupt))
                {
                    var result=engine.RunDirect(initial,()=>interrupted,delegate{},WaitForInterrupt);
                    if(interrupted && result.Ok)
                        return new ProbeResult(true,"会话或电源状态改变，已停止调速。\r\n"+result.Summary,result.Recovery);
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
