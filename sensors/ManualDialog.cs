// The editor holds drafts. Only the worker holds the short-lived permission
// to test an interface and the board handles. Changing cards never changes duty.
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

internal sealed class ManualDialog : Form
{
    private static readonly Color Ink = Color.FromArgb(18,44,50);
    private static readonly Color Teal = Color.FromArgb(0,119,104);
    private static readonly Color Pale = Color.FromArgb(220,246,239);
    private static readonly Color Muted = Color.FromArgb(77,101,107);
    private static readonly Color Paper = Color.FromArgb(241,246,246);
    private static readonly Color Orange = Color.FromArgb(157,75,12);
    private static readonly Color Mint = Color.FromArgb(107,232,204);
    private readonly bool demo;
    private readonly float scale;
    private readonly ManualProfiles profiles;
    private readonly ManualEngine engine;
    private readonly CurvePipe pipe;
    private readonly BlockingCollection<Action> operations = new BlockingCollection<Action>();
    private readonly Stopwatch clock = Stopwatch.StartNew();
    private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
    private readonly CheckBox[] checks = new CheckBox[4];
    private readonly Button[] tabs = new Button[4];
    private readonly Panel[] rows = new Panel[4];
    private readonly Panel editor, pumpRow, pumpPanel;
    private readonly Button pumpTab;
    private readonly Label pumpSpeed, pumpOutput, pumpSample;
    private readonly Label[] metrics=new Label[5], states=new Label[4];
    private readonly ManualChart graph = new ManualChart();
    private readonly Label title, hardware, selection, goal, pending, stage, countdown, hint;
    private readonly RichTextBox details;
    private readonly NumericUpDown temp, duty, floor;
    private readonly Button add, remove, save, apply, check, test, start, stop, close;
    private readonly Button automaticMode, fixedMode;
    private readonly Button[] sensors=new Button[3];
    private static readonly string[] keys={"cpu","gpu","max"};
    private readonly Label annotation;
    private readonly Label instructions;
    private const string ManualHelp = "每路可单独编辑温度曲线和下限。勾选接口并逐路试转后，点击「开始接管」。";
    private const int RevealMessage = 0x8040; // WM_APP + 64, matched by the Rust tray.
    private readonly ManualTarget[] applied = new ManualTarget[4];
    private readonly ManualFrame idle = new ManualFrame();
    private ManualFrame current;
    private enum Step { Idle, Loading, Testing, Starting, Active, Releasing, Saving }
    private Step step;
    private bool editing, confirmed, closing, showingPrompt, pumpShown;
    private volatile bool interrupted;
    private long lastBeat, validUntil;
    private int selected=1, next=-1;
    private ManualCurve Draft { get { return profiles.Lines[selected]; } }
    private string Lane { get { return ManualBank.Names[selected]; } }
    private int Mask
    {
        get
        {
            int value=0;
            for (int i=0;i<4;i++) if(checks[i].Checked)value|=1<<i;
            return value;
        }
    }

    internal static int Run(bool demo,bool automatic)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        var pipe=new CurvePipe(512);
        var profiles=new ManualProfiles(demo,pipe.Exchange(null),automatic);
        using (var form=new ManualDialog(demo,profiles,pipe))
        {
            var worker=new Thread(form.Work){Name="CH270 fan control",IsBackground=false};
            worker.Start();
            try
            {
                if (profiles.Login) form.RunHidden();
                else Application.Run(form);
            }
            finally
            {
                form.interrupted=true;
                form.operations.CompleteAdding();
                worker.Join();
                form.operations.Dispose();
            }
        }
        return 0;
    }

    // Keep the message pump, UI heartbeat and power/session notifications
    // alive without showing a window at logon. The parent can find this HWND
    // by PID and title even before the first Show().
    private void RunHidden()
    {
        using (var context=new ApplicationContext())
        {
            FormClosed+=delegate { context.ExitThread(); };
            CreateHandle();
            BeginInvoke((Action)StartLogin);
            Application.Run(context);
        }
    }
    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")]
    private static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("user32.dll", ExactSpelling=true)]
    private static extern bool GetUserObjectInformationW(IntPtr obj,int index,out int value,uint size,out uint needed);
    private static bool OnInputDesktop()
    {
        // The user may have locked the session during the parent’s startup delay,
        // before the helper could subscribe to SessionSwitch.
        const int UOI_IO=6;
        IntPtr desktop=GetThreadDesktop(GetCurrentThreadId());
        int input;
        uint needed;
        return desktop!=IntPtr.Zero &&
            GetUserObjectInformationW(desktop,UOI_IO,out input,sizeof(int),out needed) && input!=0;
    }
    private void StartLogin()
    {
        if (IsDisposed || Disposing || closing || step!=Step.Idle) return;
        StartMonitoring();
        var initial=SelectedPlans();
        if (!OnInputDesktop() || interrupted || !profiles.Login || profiles.Changed || Mask!=15 ||
            initial.Any(t=>t==null || !t.Valid || !t.Automatic))
        {
            stage.Text="未自动接管";
            details.Text="桌面已锁定、会话或曲线已变化，未写入风扇。请核对各接口和曲线。";
            instructions.Text=ManualHelp;
            Reveal();
            return;
        }
        Array.Copy(initial,applied,4);
        StartStep(Step.Starting,"正在按曲线接管",()=>engine.RunDirect(initial,Cancelled,Progress));
    }
    private void Reveal()
    {
        if (!Visible) Show();
        if (WindowState==FormWindowState.Minimized) WindowState=FormWindowState.Normal;
        Activate();
    }
    protected override void WndProc(ref Message m)
    {
        if (m.Msg==RevealMessage && profiles!=null && profiles.Login && !Disposing && !IsDisposed)
        {
            Reveal();
            return;
        }
        base.WndProc(ref m);
    }

    private void Work()
    {
        try { foreach(var action in operations.GetConsumingEnumerable())action(); }
        finally { engine.Dispose(); }
    }
    private void Post(Action f)
    {
        try { BeginInvoke(f); }
        catch(InvalidOperationException) { interrupted=true; }
    }
    private int Px(int n){ return (int)Math.Round(n*scale); }
    private Rectangle Box(int x,int y,int w,int h)
    {
        return Rectangle.FromLTRB(Px(x),Px(y),Px(x+w),Px(y+h));
    }
    private Font Face(float size,bool bold=false)
    {
        return new Font("Microsoft YaHei UI",size*scale,bold?FontStyle.Bold:FontStyle.Regular,GraphicsUnit.Pixel);
    }
    private Panel Surface(Control parent,int x,int y,int w,int h,Color color)
    {
        var p=new Panel{Bounds=Box(x,y,w,h),BackColor=color};
        parent.Controls.Add(p);
        return p;
    }
    private Label TextAt(Control parent,string text,int x,int y,int w,int h,Color fg,float size=14,
        bool bold=false,ContentAlignment alignment=ContentAlignment.MiddleLeft)
    {
        var label=new Label{Bounds=Box(x,y,w,h),Text=text,TextAlign=alignment,ForeColor=fg,
            Font=Face(size,bold),AutoEllipsis=true,UseMnemonic=false};
        parent.Controls.Add(label);
        return label;
    }
    private Button Btn(Control parent,string text,int x,int y,int w,int h,Color bg,Color ink)
    {
        var b=new Button{Text=text,Bounds=Box(x,y,w,h),FlatStyle=FlatStyle.Flat,BackColor=bg,
            ForeColor=ink,Font=Face(14,true),Cursor=Cursors.Hand,UseMnemonic=false};
        b.FlatAppearance.BorderSize=0;
        b.EnabledChanged+=delegate { b.BackColor=b.Enabled?bg:Color.FromArgb(225,234,234); };
        parent.Controls.Add(b);
        return b;
    }
    private NumericUpDown Number(Control parent,string name,int x,int min)
    {
        var n=new NumericUpDown { AccessibleName=name,Font=Face(17,true),Minimum=min,Maximum=100,
            TextAlign=HorizontalAlignment.Center,ForeColor=Ink,BorderStyle=BorderStyle.FixedSingle };
        n.Bounds=Box(x,322,91,34);
        parent.Controls.Add(n);
        n.ValueChanged+=delegate { ChangeValue(n); };
        return n;
    }

    private ManualDialog(bool demo,ManualProfiles profiles,CurvePipe pipe)
    {
        this.demo=demo;this.profiles=profiles;this.pipe=pipe;
        engine=new ManualEngine((mask,package) => demo ? (ManualBank)new ManualDemo(mask) :
            new ProbeBoard.ManualHardware(mask,package),pipe.Exchange,demo);
        engine.Reading=frame=>Post(delegate { Publish(frame); });
        current=idle;
        SuspendLayout();
        AutoScaleMode=AutoScaleMode.None;
        var area=Screen.FromPoint(Cursor.Position).WorkingArea;
        using(var g=Graphics.FromHwnd(IntPtr.Zero))
            scale=Math.Min(g.DpiX/96f,Math.Min((area.Height-58)/676f,(area.Width-28)/914f));
        Font=Face(14);
        Text="CH270 · 多路调速"+(demo?" · 离线模拟":" · 实机");
        StartPosition=FormStartPosition.CenterScreen;
        FormBorderStyle=FormBorderStyle.FixedSingle;
        MaximizeBox=false;ShowIcon=false;
        BackColor=Paper;ForeColor=Ink;
        ClientSize=Box(0,0,914,676).Size;
        TextAt(this,"风扇调速",23,12,142,40,Ink,24,true);
        var badge=TextAt(this,demo?"离线模拟 · 不写硬件":profiles.Login?"实机 · 自动调速":"实机 · 请全程在场",150,18,150,30,demo?Teal:Orange,
            13,true,ContentAlignment.MiddleCenter);
        badge.BackColor=demo?Pale:Color.FromArgb(255,238,217);
        hardware=TextAt(this,"CPU  -- °C      GPU  -- °C      系统  -- °C",320,12,568,38,Ink,15,true,ContentAlignment.MiddleRight);
        instructions=TextAt(this,profiles.Login
            ?"按已保存的四路曲线调速。最小化后继续运行，关闭窗口会停止并恢复。"
            :ManualHelp,24,51,866,24,Muted,14);

        var left=Surface(this,22,86,270,418,Color.White);
        TextAt(left,"风扇接口",15,8,113,28,Ink,15,true);
        TextAt(left,"勾选接管",144,8,108,28,Muted,13,false,ContentAlignment.MiddleRight);
        for (int n=0;n<4;n++)
        {
            int i=n;
            int y=42+(i==3?4:i)*62;
            var row=rows[i]=Surface(left,8,y,254,59,Color.White);
            var b=tabs[i]=Btn(row,ManualBank.Names[i],0,0,117,30,Color.White,Ink);
            b.TextAlign=ContentAlignment.MiddleLeft;
            b.Padding=new Padding(Px(4),0,0,0);
            b.Click+=delegate { SelectLane(i); };
            states[i]=TextAt(row,"",116,2,100,27,Muted,12,false,ContentAlignment.MiddleRight);
            metrics[i]=TextAt(row,"-- RPM   ·   输出 --",9,29,235,25,Muted,13);
            metrics[i].Cursor=states[i].Cursor=Cursors.Hand;
            metrics[i].Click+=delegate { SelectLane(i); };
            states[i].Click+=delegate { SelectLane(i); };
            row.Click+=delegate { SelectLane(i); };
            var tick=checks[i]=new CheckBox {Bounds=Box(219,1,34,30),CheckAlign=ContentAlignment.MiddleCenter,
                AccessibleName="接管 "+ManualBank.Names[i],Cursor=Cursors.Hand};
            tick.Checked=profiles.Login;
            tick.CheckedChanged+=delegate { SelectionChanged(i); };
            row.Controls.Add(tick);
        }
        TextAt(left,"SYS_FAN3",17,228,116,30,Muted,14,true);
        TextAt(left,"未接风扇",142,228,109,30,Muted,13,false,ContentAlignment.MiddleRight);
        TextAt(left,"已禁用",17,256,220,22,Muted,13);
        pumpRow=Surface(left,8,352,254,59,Color.White);
        pumpTab=Btn(pumpRow,"PUMP_SYS",0,0,122,30,Color.White,Ink);
        pumpTab.TextAlign=ContentAlignment.MiddleLeft;
        pumpTab.Padding=new Padding(Px(4),0,0,0);
        var monitor=TextAt(pumpRow,"仅监测",134,0,109,29,Teal,13,true,ContentAlignment.MiddleRight);
        metrics[ManualBank.Pump]=TextAt(pumpRow,"-- RPM   ·   输出 --",9,29,235,25,Muted,13);
        foreach(Control item in new Control[]{pumpTab,pumpRow,monitor,metrics[ManualBank.Pump]})
        {
            item.Cursor=Cursors.Hand;
            item.Click+=delegate { ShowPump(); };
        }
        pumpPanel=Surface(this,306,86,586,418,Color.White);
        TextAt(pumpPanel,"PUMP_SYS  ·  接口监测",20,12,380,35,Ink,18,true);
        TextAt(pumpPanel,"只读",464,14,98,31,Teal,14,true,ContentAlignment.MiddleCenter).BackColor=Pale;
        var rpmBox=Surface(pumpPanel,20,75,263,125,Paper);
        var dutyBox=Surface(pumpPanel,302,75,263,125,Paper);
        TextAt(rpmBox,"实测转速",16,12,224,28,Muted);
        TextAt(dutyBox,"实际输出",16,12,224,28,Muted);
        pumpSpeed=TextAt(rpmBox,"-- RPM",16,41,239,62,Ink,28,true);
        pumpOutput=TextAt(dutyBox,"--",16,41,239,62,Teal,28,true);
        pumpSample=TextAt(pumpPanel,"尚未采样",20,214,544,30,Muted,13);
        Surface(pumpPanel,20,254,545,1,Paper);
        TextAt(pumpPanel,"此接口只读取反馈，未启用调速。",20,267,544,33,Ink,16,true);
        TextAt(pumpPanel,"未接入设备时可能没有转速。空闲时可点「刷新读数」，接管其他风扇时随采样更新。",20,301,544,53,Muted,14);
        var back=Btn(pumpPanel,"返回风扇曲线",20,363,148,38,Pale,Teal);
        back.Click+=delegate { SelectLane(selected); };
        pumpPanel.Visible=false;

        editor=Surface(this,306,86,586,418,Color.White);
        title=TextAt(editor,"",18,9,240,36,Ink,18,true);
        selection=TextAt(editor,"",260,12,97,30,Muted,13,false,ContentAlignment.MiddleRight);
        add=Btn(editor,"＋ 加点",368,12,95,31,Paper,Ink);
        remove=Btn(editor,"删除节点",470,12,98,31,Paper,Ink);
        automaticMode=Btn(editor,"自动曲线",18,51,101,31,Pale,Teal);
        fixedMode=Btn(editor,"固定输出",123,51,99,31,Paper,Ink);
        automaticMode.Click+=delegate { SetMode(true,Draft.Source); };
        fixedMode.Click+=delegate { SetMode(false,Draft.Source); };
        TextAt(editor,"温度来源",239,51,72,31,Muted,13);
        for(int n=0;n<3;n++)
        {
            int i=n;
            var b=sensors[i]=Btn(editor,new[]{"CPU","GPU","两者取高"}[i],313+76*i,51,i==2?103:72,31,Paper,Ink);
            b.AccessibleName="温度来源 "+ManualTarget.SourceLabel(keys[i]);
            b.Click+=delegate { SetMode(true,keys[i]); };
        }
        graph.Bounds=Box(15,89,552,171);
        graph.Font=Face(12);
        graph.Edited+=RefreshEditor;
        editor.Controls.Add(graph);
        annotation=TextAt(editor,"",19,258,550,27,Muted,13);
        Surface(editor,18,286,550,1,Paper);
        TextAt(editor,"温度  °C",18,293,113,26,Muted,13);
        TextAt(editor,"节点输出  %",138,293,113,26,Muted,13);
        TextAt(editor,"手动下限  %",258,293,124,26,Orange,13,true);
        temp=Number(editor,"节点温度（摄氏度）",18,20);
        duty=Number(editor,"节点输出（百分比）",138,1);
        floor=Number(editor,"手动下限（百分比）",258,1);
        goal=TextAt(editor,"",359,306,208,45,Teal,18,true,ContentAlignment.MiddleRight);
        pending=TextAt(editor,"",18,365,270,37,Muted,13);
        save=Btn(editor,demo?"暂存曲线":"保存曲线",294,365,112,37,Paper,Ink);
        apply=Btn(editor,"应用到本路",415,365,153,37,Teal,Color.White);

        var bottom=Surface(this,22,512,870,96,Ink);
        stage=TextAt(bottom,"待检查",16,10,216,32,Mint,16,true);
        countdown=TextAt(bottom,"",14,43,218,36,Color.FromArgb(189,212,214),13);
        // Native auto-scroll keeps one accessible control even on a long error.
        details=new RichTextBox{ReadOnly=true,Multiline=true,BorderStyle=BorderStyle.None,BackColor=Ink,
            ForeColor=Color.White,Font=Face(12),Bounds=Box(239,4,617,88),AccessibleName="多路调速状态和恢复结果",
            DetectUrls=false,TabStop=false,ScrollBars=RichTextBoxScrollBars.Vertical};
        bottom.Controls.Add(details);
        details.Text=profiles.Writable?"自动曲线按温度持续调速，固定输出取选中节点。两种模式都保留温度保护。\r\n不勾选时只读取转速。拖动或保存曲线不会开始接管。"
            :"原曲线文件异常，仅允许查看反馈。请检查配置文件。";
        check=Btn(this,"只读检查",22,617,117,41,Color.White,Teal);
        test=Btn(this,"全速试转",147,617,183,41,Teal,Color.White);
        start=Btn(this,"开始接管",338,617,116,41,Teal,Color.White);
        stop=Btn(this,"停止并恢复",462,617,130,41,Orange,Color.White);
        hint=TextAt(this,"关闭、锁屏或挂起时尝试恢复",602,617,204,41,Muted,13,false,ContentAlignment.MiddleCenter);
        close=Btn(this,"关闭",813,617,79,41,Color.White,Ink);

        add.Click+=delegate { if(Draft.Split())RefreshEditor(); };
        remove.Click+=delegate { if(Draft.Remove())RefreshEditor(); };
        save.Click+=delegate { SaveDraft(); };
        apply.Click+=delegate { ApplyOne(); };
        check.Click+=delegate { BeginCheck(); };
        test.Click+=delegate { BeginTest(); };
        start.Click+=delegate { BeginRun(); };
        stop.Click+=delegate { Interrupt(); };
        close.Click+=delegate { Close(); };
        timer.Interval=200;
        timer.Tick+=delegate { Tick(); };
        SelectLane(1);
        ResumeLayout(false);
    }

    // The combo port has a telemetry page, never a curve, target or mask bit.
    private void ShowPump()
    {
        if(step!=Step.Idle && step!=Step.Active)return;
        pumpShown=true;
        editor.Visible=false;
        pumpPanel.Visible=true;
        rows[selected].BackColor=tabs[selected].BackColor=Color.White;
        tabs[selected].ForeColor=Ink;
        pumpRow.BackColor=pumpTab.BackColor=Pale;
        pumpTab.ForeColor=Teal;
        Buttons();
    }
    private void SelectLane(int slot)
    {
        if(slot<0 || slot>=4) return;
        pumpShown=false;
        pumpPanel.Visible=false;
        editor.Visible=true;
        pumpRow.BackColor=pumpTab.BackColor=Color.White;
        pumpTab.ForeColor=Ink;
        selected=slot;
        graph.Bind(Draft);
        graph.AccessibleName=Lane+" 温度与输出节点";
        for(int i=0;i<4;i++)
        {
            rows[i].BackColor=tabs[i].BackColor=i==slot?Pale:Color.White;
            tabs[i].ForeColor=i==slot?Teal:Ink;
        }
        RefreshEditor();
    }
    private void SetMode(bool automatic,string source)
    {
        if(step!=Step.Idle || pumpShown || (Draft.Automatic==automatic && Draft.Source==source))return;
        Draft.Automatic=automatic;
        Draft.Source=source;
        if(validUntil!=0 && checks[selected].Checked)
            InvalidateApproval("调速模式或温度来源已变更，请重新检查。");
        RefreshEditor();
    }
    private static void Mark(Button b,bool chosen)
    {
        b.BackColor=chosen?(b.Enabled?Teal:Color.FromArgb(159,230,213)):Paper;
        b.ForeColor=chosen && b.Enabled?Color.White:Ink;
    }
    private static string Degrees(int tenths)
    {
        return tenths<50?"-- °C":(tenths/10.0).ToString("0.#")+" °C";
    }
    private void ShowTarget(ManualTarget value)
    {
        bool live=step==Step.Active && !interrupted && applied[selected]!=null;
        bool changed=live && current.Plans[selected]!=value.Token;
        bool hasReading=live || (Armed && checks[selected].Checked);
        int input=hasReading?value.Input(current.Cpu,current.Gpu):-1;
        int target=value.Automatic && !hasReading ? -1 : value.Demand(current.Cpu,current.Gpu);
        graph.Tracking(input,target);
        goal.Text=(value.Automatic ? (changed?"草稿目标  ":"曲线目标  ") : "固定目标  ")+(target<1?"--":target.ToString())+"%";
        goal.ForeColor=changed?Orange:Teal;
        if(value.Automatic && input>=50 && target>0)
        {
            string chip=value.Source=="max"?(current.Cpu>=current.Gpu?"CPU":"GPU"):value.Source.ToUpperInvariant();
            annotation.Text=(live?"":"检查时  ")+chip+"  "+Degrees(input)+"   ·   橙点为"+(changed?"草稿":"曲线")+"目标   ·   横向虚线为本路下限";
        }
        else annotation.Text=value.Automatic?"拖动调整节点，点击空白处加点。横向虚线为本路下限。":
            "选择节点设置固定输出，温度只用于保护。横向虚线为本路下限。";
    }
    private void ChangeValue(NumericUpDown input)
    {
        if(editing) return;
        if(input==floor) Draft.Minimum=(int)floor.Value;
        else Draft.Move((int)temp.Value,(int)duty.Value);
        RefreshEditor();
    }
    private void RefreshEditor()
    {
        editing=true;
        try
        {
            temp.Minimum=20;temp.Maximum=100;
            temp.Value=Draft.Active.Temp;
            temp.Minimum=Draft.Left;temp.Maximum=Draft.Right;
            duty.Value=Draft.Active.Duty;
            floor.Value=Draft.Minimum;
        }
        finally {editing=false;}
        selection.Text="节点 "+(Draft.Selected+1)+" / "+Draft.Count;
        title.Text=Lane+"  ·  "+(Draft.Automatic?"自动曲线":"固定输出");
        graph.Invalidate();
        UpdateRows();
        Buttons();
    }

    private void UpdateRows()
    {
        for (int i=0;i<4;i++)
        {
            var plan=applied[i]??profiles.Lines[i].Target;
            if(applied[i]!=null)
            {
                int demand=current.Demands[i];
                states[i].Text=(plan.Automatic?"自动 ":"固定 ")+(demand==0?"--":demand.ToString())+"%";
                states[i].ForeColor=Teal;
            }
            else
            {
                states[i].Text=!plan.Valid?"需调整曲线":plan.Automatic?
                    (plan.Source=="max"?"两者取高":plan.Source.ToUpperInvariant()):"固定 "+plan.Duty+"%";
                states[i].ForeColor=plan.Valid?Muted:Orange;
            }
        }
    }

    private bool Armed { get { return validUntil>0 && !interrupted && clock.ElapsedMilliseconds<validUntil; } }
    private void Buttons()
    {
        bool free=step==Step.Idle;
        bool active=step==Step.Active && !interrupted;
        bool editable=(free || active) && !pumpShown;
        foreach(var c in checks)c.Enabled=free;
        bool valid=pumpShown || Mask==0 || (profiles.Writable &&
            Enumerable.Range(0,4).All(i=>!checks[i].Checked || profiles.Lines[i].Target.Valid));
        check.Enabled=free && valid;
        check.Text=pumpShown?"刷新读数":"只读检查";
        test.Visible=start.Visible=!pumpShown;
        test.Text=Armed && next>=0?"试转 "+ManualBank.Names[next]:"全速试转";
        test.Enabled=!pumpShown && free && valid && Armed && next>=0;
        start.Enabled=!pumpShown && free && valid && Armed && next<0;
        close.Enabled=free;
        stop.Enabled=!free && step!=Step.Releasing && step!=Step.Saving && !interrupted;
        graph.Enabled=temp.Enabled=duty.Enabled=floor.Enabled=editable;
        add.Enabled=editable && Draft.Count<12;
        remove.Enabled=editable && Draft.Count>2;
        save.Enabled=free && !pumpShown && profiles.Writable && profiles.Changed;
        var old=applied[selected];
        var wanted=Draft.Target;
        bool changed=old!=null && old.Token!=wanted.Token;
        bool waiting=active && old!=null && current.Plans[selected]!=old.Token;
        automaticMode.Enabled=fixedMode.Enabled=free && !pumpShown;
        Mark(automaticMode,Draft.Automatic);
        Mark(fixedMode,!Draft.Automatic);
        for(int i=0;i<sensors.Length;i++)
        {
            sensors[i].Enabled=free && Draft.Automatic && !pumpShown;
            Mark(sensors[i],Draft.Automatic && Draft.Source==keys[i]);
        }
        ShowTarget(wanted);
        apply.Enabled=active && !pumpShown && changed && wanted.Valid && !waiting;
        apply.Text=waiting?"等待下一次采样":wanted.Automatic?
            (active && old!=null && !changed?"曲线已应用":"应用本路曲线"):
            active && old!=null?(changed?"应用 "+wanted.Duty+"%":"已应用 "+old.Duty+"%"):"应用到本路";
        pending.ForeColor=Muted;
        if(!wanted.Valid)
        {
            pending.ForeColor=Orange;
            pending.Text="升温时输出不能下降，请调整节点";
        }
        else if(active && old==null)pending.Text="本次未接管此接口";
        else if(active && (changed || waiting))
        {
            pending.ForeColor=Orange;
            pending.Text=waiting?"等待本路更新":"草稿尚未应用，原方案继续运行";
        }
        else if(Draft.Active.Duty<wanted.Floor)
        {
            pending.ForeColor=Orange;
            pending.Text="节点低于下限，最低输出 "+wanted.Floor+"%";
        }
        else if(active)pending.Text=wanted.Automatic?"按温度调速中，停止后可保存":"已应用固定输出，温度仅作保护";
        else if(!profiles.Writable)pending.Text="原配置异常，仅可查看反馈";
        else if(!valid)pending.Text="请检查已勾选的曲线";
        else pending.Text=profiles.Changed?(demo?"仅本次模拟有效":"温度来源、曲线或下限未保存"):
            wanted.Automatic?"启动后按曲线持续调速":"接管时使用本路选中点";
    }

    private void SelectionChanged(int i)
    {
        if(step!=Step.Idle)return;
        if(checks[i].Checked)SelectLane(i);
        if(validUntil!=0)InvalidateApproval("接管接口已变化，请重新检查。");
        else
        {
            countdown.Text=Mask==0?"仅查看反馈":"已勾选 "+checks.Count(x=>x.Checked)+" 路";
            Buttons();
        }
    }

    private void InvalidateApproval(string reason)
    {
        validUntil=0;next=-1;confirmed=false;
        operations.Add(delegate { engine.Reset(); });
        stage.Text="等待重新检查";
        details.Text=reason;
        countdown.Text="";
        Buttons();
    }

    private void Publish(ManualFrame frame)
    {
        current=frame;
        bool running=frame.Commands.Any(t=>t>0);
        if(running && (interrupted || step==Step.Releasing))return;
        if(running && step==Step.Starting)
        {
            step=Step.Active;
        }
        for(int i=0;i<=ManualBank.Pump;i++)
        {
            var value=frame.Readings[i];
            if(!value.HasValue) {metrics[i].Text="暂无反馈";continue;}
            var r=value.Value;
            metrics[i].Text=r.Rpm+" RPM  ·  实际输出 "+r.Duty+"%";
        }
        var pump=frame.Readings[ManualBank.Pump];
        pumpSpeed.Text=pump.HasValue?pump.Value.Rpm+" RPM":"-- RPM";
        pumpOutput.Text=pump.HasValue?pump.Value.Duty+"%":"--";
        pumpSample.Text=(pump.HasValue?"最近一次反馈":"未取得接口反馈")+"   ·   "+DateTime.Now.ToString("HH:mm:ss");
        var source=frame.Readings.FirstOrDefault(v=>v.HasValue);
        int cpu=frame.Cpu, board=frame.SystemTemp;
        if(cpu==0 && source.HasValue)
        {
            cpu=(int)Math.Ceiling(source.Value.Cpu*10);
            board=(int)Math.Ceiling(source.Value.Board*10);
        }
        hardware.Text="CPU  "+Degrees(cpu)+"      GPU  "+Degrees(frame.Gpu)+"      系统  "+Degrees(board);
        if(!running)return;
        UpdateRows();
        Buttons();
        stage.Text=frame.Protecting?"高温保护":applied.Any(t=>t!=null && t.Automatic)?"自动调速中":"固定输出中";
        stage.ForeColor=frame.Protecting?Color.FromArgb(255,197,122):Mint;
        countdown.Text=frame.Seconds+" 秒   ·   "+frame.Commands.Count(v=>v>0)+" 路";
        string text=String.Join("\r\n",Enumerable.Range(0,4).Where(i=>frame.Commands[i]!=0).Select(i=>{
            var r=frame.Readings[i].Value;
            var plan=applied[i];
            string sensor=plan.Automatic?(plan.Source=="max"?(frame.Cpu>=frame.Gpu?"CPU":"GPU"):
                plan.Source.ToUpperInvariant())+" "+Degrees(frame.Inputs[i]):"固定";
            return ManualBank.Names[i]+"  ·  "+sensor+"  ·  目标 "+frame.Demands[i]+"%  ·  指令 "+
                frame.Commands[i]+"%  ·  输出 "+r.Duty+"%  ·  "+r.Rpm+" RPM";
        }));
        if(details.Text!=text)details.Text=text;
    }
    private void ClearCommands()
    {
        Array.Clear(applied,0,4);
        UpdateRows();
        for(int i=0;i<4;i++)
        {
            if(current.Commands[i]!=0) metrics[i].Text="已停止，见下方恢复结果";
        }
        current=idle;
        hardware.Text="CPU  -- °C      GPU  -- °C      系统  -- °C";
    }

    private bool Cancelled()
    {
        if(clock.ElapsedMilliseconds-Interlocked.Read(ref lastBeat)>2000)interrupted=true;
        return interrupted;
    }
    private bool Here { get { return demo || ActiveForm==this; } }
    private bool Confirm(string titleText,string question)
    {
        if(showingPrompt || !Here) return false;
        showingPrompt=true;
        try
        {
            return MessageBox.Show(this,question,demo?"离线模拟 · "+titleText:"实机 · "+titleText,
                MessageBoxButtons.YesNo,MessageBoxIcon.Warning,MessageBoxDefaultButton.Button2)==DialogResult.Yes;
        }
        finally { showingPrompt=false; }
    }

    private void SaveDraft()
    {
        if(!save.Enabled || step!=Step.Idle || !profiles.Writable)return;
        string snapshot=profiles.Encode();
        step=Step.Saving;
        Buttons();
        operations.Add(delegate {
            bool ok=false;
            try {ok=pipe.Exchange("save "+snapshot)==(demo?"temporary":"saved");}
            catch(Exception) {}
            Post(delegate {
                step=Step.Idle;
                if(ok)profiles.Saved(snapshot);
                RefreshEditor();
                pending.Text=ok?(demo?"仅本次模拟暂存":"已保存四路温度来源、曲线和下限"):"保存失败，原文件保持不变";
                if(!ok)pending.ForeColor=Orange;
                if(closing)Close();
            });
        });
    }

    private ManualTarget[] SelectedPlans()
    {
        return Enumerable.Range(0,4).Select(i=>checks[i].Checked ? profiles.Lines[i].Target:null).ToArray();
    }
    private void BeginCheck()
    {
        if(step!=Step.Idle || showingPrompt || !Here)return;
        if(!check.Enabled)return;
        int mask=pumpShown?0:Mask;
        var plans=mask==0?null:SelectedPlans();
        interrupted=false;
        confirmed=false;
        StartStep(Step.Loading,"正在检查",()=>engine.Check(mask,Cancelled,plans));
    }

    private void BeginTest()
    {
        if(pumpShown || !test.Enabled || !Armed || step!=Step.Idle || next<0)return;
        int slot=next;
        string name=ManualBank.Names[slot];
        SelectLane(slot);
        var state=current.States[slot];
        string question="仅对 "+name+" 进行一次 100% 满速试转，约 3 秒。试转后先恢复并核对原指令。\r\n\r\n"+
            "当前为"+(state.Manual?"手动":"自动")+"模式，"+state.Feedback.Rpm+" RPM，输出 "+state.Feedback.Duty+"%。\r\n";
        if(!demo)
            question+=(slot==0?"请确认 CPU_FAN 直连 CPU 散热风扇，未接水泵或集线器。":"请确认本路只接一把独立机箱风扇。")+
                (engine.Msi?"\r\nMSI 后台仍在，请确认它没有调节这个接口。":"")+
                "\r\n确认没有其他软件调速，并在低负载下全程在场。强制结束进程可能无法恢复。";
        if(!Confirm("确认试转 "+name,question+"\r\n\r\n确认以上条件并试转？") ||
            !Armed || slot!=next || !Here || step!=Step.Idle)return;
        confirmed=true;
        StartStep(Step.Testing,"正在试转 "+name,()=>engine.Test(slot,true,Cancelled,Progress));
    }

    private void BeginRun()
    {
        if(pumpShown || !Armed || step!=Step.Idle || next!=-1 || !confirmed)return;
        if(!start.Enabled)return;
        var initial=SelectedPlans();
        string text=String.Join("\r\n",Enumerable.Range(0,4).Where(i=>initial[i]!=null).Select(i=>
            ManualBank.Names[i]+"   "+initial[i].Summary));
        string msg="确认接管以下接口？启动时从满速逐步回落。\r\n\r\n"+text+
            "\r\n\r\n自动曲线会随温度变化。请确认每把风扇在设定下限能稳定运转。"+
            (demo?"":"\r\n请保持在场。停止时尝试恢复原模式和原指令，强制退出无法保证恢复。");
        if(!Confirm("开始接管",msg)|| !Armed || step!=Step.Idle || !confirmed || !Here)return;
        Array.Copy(initial,applied,4);
        StartStep(Step.Starting,"正在确认接管",()=>engine.Run(initial,Cancelled,Progress));
    }

    private void ApplyOne()
    {
        int slot=selected;
        if(step!=Step.Active || interrupted || !apply.Enabled || !Here || applied[slot]==null)return;
        var value=Draft.Target;
        if(!value.Valid || value.Source!=applied[slot].Source)return;
        if(!demo && value.Automatic && value.Floor<applied[slot].Floor &&
            !Confirm("确认降低下限",Lane+" 的下限将变为 "+value.Floor+"%。请确认该输出下风扇能稳定运转。继续？"))return;
        if(!demo && !value.Automatic && value.Duty < applied[slot].Duty && value.Duty<(slot==0?60:40)
            && !Confirm("确认降低输出",Lane+" 将调至 "+value.Duty+"%。请确认本风扇可以在该输出下稳定运转。继续？"))return;
        if(step!=Step.Active || interrupted || selected!=slot || !Here)return;
        engine.Apply(slot,value);
        applied[slot]=value;
        RefreshEditor();
    }

    private void Progress(string msg)
    {
        Post(delegate {
            if(msg.Contains(Probe.RecoveryLabel))
            {
                if(step==Step.Active || step==Step.Starting)step=Step.Releasing;
                stage.Text="正在核对恢复";
                Buttons();
            }
            details.Text=msg;
        });
    }

    private void StartStep(Step action,string label,Func<ProbeResult> work)
    {
        step=action;
        validUntil=0;
        stage.Text=label;
        stage.ForeColor=Mint;
        countdown.Text="";
        details.Text="正在核对接线选择、主板状态和传感器反馈…";
        Interlocked.Exchange(ref lastBeat,clock.ElapsedMilliseconds);
        Buttons();
        operations.Add(delegate {
            ProbeResult r;
            try {r=work();}
            catch(Exception e)
            {
                try {engine.Reset();}catch(Exception) {}
                r=new ProbeResult(false,"会话异常，请核实接口状态。"+e.Message);
            }
            Post(delegate { Finish(action,r); });
        });
    }
    private void Finish(Step action,ProbeResult result)
    {
        step=Step.Idle;
        next=-1;
        details.Text=action==Step.Testing?TrialSummary(result.Summary):result.Summary;
        countdown.Text="";
        stage.ForeColor=result.Ok?Mint:Color.FromArgb(255,192,119);
        bool controlling=action==Step.Starting;
        bool closeRestored=profiles.Login && controlling && closing && result.Ok && !profiles.Changed;
        if(controlling)
        {
            ClearCommands();
            instructions.Text=ManualHelp;
        }
        if(result.Ok && !controlling && !Cancelled() && Mask!=0 &&
            (action!=Step.Loading || engine.NextSlot>=0))
        {
            validUntil=clock.ElapsedMilliseconds+60000;
            next=engine.NextSlot;
            stage.Text=action==Step.Loading?"检查通过":"试转通过，已恢复";
            if(next>=0)SelectLane(next);
            Tick();
        }
        else
        {
            confirmed=false;
            if(!controlling && result.Ok && Mask!=0)operations.Add(delegate {engine.Reset();});
            if(controlling)
                stage.Text=result.Ok?"已停止，已恢复":"已停止，请核对";
            else if(action==Step.Loading)
            {
                stage.Text=result.Ok?"读数已更新":"检查未通过";
                if(result.Ok && pumpShown)details.Text="PUMP_SYS 仅监测。返回风扇曲线后，需重新检查所选风扇。";
            }
            else stage.Text="试转已中止";
            if((!result.Ok || controlling) && !closeRestored) Reveal();
            // The logon panel already displays the failure and per-header
            // recovery details. Never block it behind a second modal prompt.
            if(!result.Ok && !demo && action!=Step.Loading && !profiles.Login)
                MessageBox.Show(this,result.Summary,"请核对接口状态",MessageBoxButtons.OK,MessageBoxIcon.Warning);
        }
        Buttons();
        if(closing)
        {
            closing=false;
            if(closeRestored || (result.Ok && action!=Step.Testing && !controlling))Close();
        }
    }

    private static string TrialSummary(string text)
    {
        // Keep the reason, restoration status and measurements in the
        // four visible rows, even if a trial was interrupted.
        var lines=text.Split(new[]{"\r\n"},StringSplitOptions.None);
        if(lines.Length!=5 || !lines[0].StartsWith("试转前") || !lines[2].StartsWith("释放后"))return text;
        return String.Join("\r\n",lines[4],lines[3],lines[0]+"      "+lines[2],lines[1]);
    }

    private void Interrupt()
    {
        interrupted=true;
        if(step==Step.Idle)
        {
            if(validUntil>0)InvalidateApproval("检查已失效，请重新检查。");
            return;
        }
        if(step!=Step.Releasing && step!=Step.Saving)
        {
            stage.Text=step==Step.Loading?"正在停止检查":"正在停止并恢复";
            countdown.Text="请等待最终回读";
        }
        Buttons();
    }
    private void Tick()
    {
        if((step!=Step.Idle || validUntil>0) && !interrupted)Cancelled();
        Interlocked.Exchange(ref lastBeat,clock.ElapsedMilliseconds);
        if(interrupted && step!=Step.Releasing && step!=Step.Saving && (step!=Step.Idle || validUntil>0))
        {
            Interrupt();
            return;
        }
        if(validUntil==0 || step!=Step.Idle)return;
        long left=validUntil-clock.ElapsedMilliseconds;
        if(left<=0) InvalidateApproval("确认已过期。请重新检查，未自动启动。");
        else countdown.Text=(next<0?"确认启动":"确认试转")+"  ·  剩余 "+((left+999)/1000)+" 秒";
    }
    private void SessionChanged(object sender,SessionSwitchEventArgs e){interrupted=true;}
    private void PowerChanged(object sender,PowerModeChangedEventArgs e)
    {
        if(e.Mode!=PowerModes.StatusChange)interrupted=true;
    }
    private void StartMonitoring()
    {
        if(timer.Enabled)return;
        SystemEvents.SessionSwitch+=SessionChanged;
        SystemEvents.PowerModeChanged+=PowerChanged;
        Interlocked.Exchange(ref lastBeat,clock.ElapsedMilliseconds);
        timer.Start();
    }
    protected override void OnShown(EventArgs e)
    {
        StartMonitoring();
        base.OnShown(e);
    }
    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        if(profiles.Login && e.CloseReason==CloseReason.WindowsShutDown)
        {
            // Start releasing at WM_QUERYENDSESSION. Don't veto logoff for
            // the slower readback; Run() still joins the hardware worker.
            interrupted=true;
        }
        else if(step!=Step.Idle)
        {
            e.Cancel=true;
            closing=true;
            Interrupt();
        }
        else if(!demo && profiles.Changed && profiles.Writable && e.CloseReason==CloseReason.UserClosing &&
            !Confirm("退出多路调速","温度来源、曲线或下限还没有保存。确认放弃本次修改并关闭？"))
            e.Cancel=true;
        base.OnFormClosing(e);
    }
    protected override void OnFormClosed(FormClosedEventArgs e)
    {
        timer.Dispose();
        SystemEvents.SessionSwitch-=SessionChanged;
        SystemEvents.PowerModeChanged-=PowerChanged;
        base.OnFormClosed(e);
    }
}
