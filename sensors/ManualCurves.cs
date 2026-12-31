using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

// Optional six-field suffix on automatic curves. Keep old tokens unchanged
// when echoing them to the parent, but evaluate them with the instant profile.
internal sealed class ManualResponse
{
    internal readonly int Window, Rise, Fall, Up, Down, Band;
    internal static readonly ManualResponse Instant = new ManualResponse(1,0,3,100,5,0);
    private ManualResponse(int window,int rise,int fall,int up,int down,int band)
    {
        if (window<1 || window>7 || window%2==0 || rise<0 || rise>5 || fall<1 || fall>10 ||
            up<1 || up>100 || down<1 || down>100 || band<0 || band>5)
            throw new InvalidDataException("响应参数超出范围。");
        Window=window; Rise=rise; Fall=fall; Up=up; Down=down; Band=band;
    }
    internal static ManualResponse Decode(string text)
    {
        var fields=text.Split(':');
        var values=new int[6];
        if (fields.Length!=values.Length) throw new InvalidDataException("响应参数数量不正确。");
        for (int i=0;i<values.Length;i++)
            if (!Int32.TryParse(fields[i], NumberStyles.None, CultureInfo.InvariantCulture, out values[i]))
                throw new InvalidDataException("响应参数格式不正确。");
        return new ManualResponse(values[0],values[1],values[2],values[3],values[4],values[5]);
    }
    internal string Encode()
    {
        return String.Format(CultureInfo.InvariantCulture,"{0}:{1}:{2}:{3}:{4}:{5}",Window,Rise,Fall,Up,Down,Band);
    }
}

// An immutable copy. Editing, selecting a node, or saving a draft must not
// change the source or the points being used on the worker thread.
internal sealed class ManualTarget
{
    internal readonly int Floor, Duty;
    internal readonly string Source, Token;
    internal readonly ManualResponse Response;
    private readonly ManualCurve.Node[] nodes;
    internal bool Automatic { get { return Source != null; } }
    internal bool NeedsGpu { get { return Source == "gpu" || Source == "max"; } }
    internal bool NeedsCpu { get { return Source == "cpu" || Source == "max"; } }
    internal bool Valid { get; private set; }
    internal ManualTarget(int floor, int point)
    {
        if (floor < 1 || floor > 100 || point < 1 || point > 100)
            throw new ArgumentOutOfRangeException("floor");
        Floor = floor;
        Duty = Math.Max(floor, point);
        Token = String.Format(CultureInfo.InvariantCulture, "{0}:{1}", Floor,Duty);
        Valid = true;
    }
    internal ManualTarget(ManualCurve curve) : this(curve.Minimum,curve.Active.Duty)
    {
        if (!curve.Automatic) return;
        Source = curve.Source;
        Response = curve.Response ?? ManualResponse.Instant;
        Token = curve.Encode();
        nodes = new ManualCurve.Node[curve.Count];
        for (int i=0; i<nodes.Length; i++)
        {
            nodes[i]=curve[i];
            if(i>0 && nodes[i].Duty<nodes[i-1].Duty) Valid=false;
        }
    }
    internal int Input(int cpu,int gpu)
    {
        if (!Automatic || (NeedsGpu && gpu<50) || (NeedsCpu && cpu<50)) return -1;
        return Source=="max" ? Math.Max(cpu,gpu) : Source=="gpu" ? gpu : cpu;
    }
    internal int Demand(int cpu,int gpu)
    {
        return DemandAt(Input(cpu,gpu));
    }
    internal int DemandAt(int x)
    {
        if (!Automatic) return Duty;
        if (x<0 || !Valid) return -1;
        int target=nodes[0].Duty;
        for (int i=1; i<nodes.Length && x>nodes[i-1].Temp*10; i++)
        {
            int left=nodes[i-1].Temp*10, right=nodes[i].Temp*10;
            if (x>=right) { target=nodes[i].Duty; continue; }
            int width=right-left;
            target=(nodes[i-1].Duty*(right-x)+nodes[i].Duty*(x-left)+width/2)/width;
            break;
        }
        return Math.Max(Floor,target);
    }
    internal static string SourceLabel(string source)
    {
        return source=="max" ? "CPU / GPU 取高" : source=="gpu" ? "GPU 温度" : "CPU 温度";
    }
    internal string Summary
    {
        get { return (Automatic ? SourceLabel(Source) : "固定 "+Duty+"%")+"   ·   下限 "+Floor+"%"; }
    }
}

internal sealed class ManualCurve
{
    internal struct Node
    {
        internal readonly int Temp, Duty;
        internal Node(int temp, int duty) { Temp = temp; Duty = duty; }
    }
    private readonly List<Node> points = new List<Node>();
    internal bool Automatic;
    internal ManualResponse Response { get; private set; }
    private string source = "cpu";
    internal string Source
    {
        get { return source; }
        set {
            if (value!="cpu" && value!="gpu" && value!="max") throw new InvalidDataException("温度来源无效。");
            source=value;
        }
    }
    private int minimum;
    internal int Minimum
    {
        get { return minimum; }
        set { if (value < 1 || value > 100) throw new ArgumentOutOfRangeException("value"); minimum = value; }
    }
    internal int Selected { get; private set; }
    internal Node Active { get { return points[Selected]; } }
    internal int Count { get { return points.Count; } }
    internal Node this[int i] { get { return points[i]; } }
    internal ManualTarget Target { get { return new ManualTarget(this); } }

    internal static ManualCurve Decode(string text)
    {
        var line = new ManualCurve();
        string[] mode=text.Split('@');
        if (mode.Length!=2) throw new InvalidDataException("缺少温度来源。");
        line.Source=mode[0];
        string[] parts = mode[1].Split('/');
        string[] settings = parts[0].Split('~');
        int low;
        if (parts.Length != 2 || settings.Length>2 || !Int32.TryParse(settings[0], out low) || low < 1 || low > 100)
            throw new InvalidDataException("曲线下限不合法。");
        line.Minimum = low;
        if (settings.Length==2) line.Response=ManualResponse.Decode(settings[1]);
        foreach (string pair in parts[1].Split(','))
        {
            int t, duty;
            var p = pair.Split(':');
            if (p.Length != 2 || !Int32.TryParse(p[0], out t) || !Int32.TryParse(p[1], out duty)
                || t < 20 || t > 100 || duty < 1 || duty > 100 || line.Count >= 12
                || (line.Count > 0 && t <= line.points[line.Count - 1].Temp))
                throw new InvalidDataException("曲线节点不合法。");
            line.points.Add(new Node(t, duty));
        }
        if (line.Count < 2 || line.Encode() != text) throw new InvalidDataException("曲线节点数量或格式异常。");
        line.Select(Enumerable.Range(0, line.Count).OrderBy(i => Math.Abs(line[i].Temp - 55)).First());
        return line;
    }
    internal string Encode()
    {
        return Source + "@" + Minimum.ToString(CultureInfo.InvariantCulture) +
            (Response==null ? "" : "~"+Response.Encode()) + "/" +
            String.Join(",", points.Select(p => String.Format(CultureInfo.InvariantCulture, "{0}:{1}", p.Temp, p.Duty)));
    }
    internal void Select(int i)
    {
        if (i < 0 || i >= Count) throw new ArgumentOutOfRangeException("i");
        Selected = i;
    }
    internal int Left { get { return Selected == 0 ? 20 : points[Selected - 1].Temp + 1; } }
    internal int Right { get { return Selected == Count - 1 ? 100 : points[Selected + 1].Temp - 1; } }
    internal void Move(int temp, int duty)
    {
        points[Selected] = new Node(Math.Max(Left, Math.Min(Right, temp)), Math.Max(1, Math.Min(100, duty)));
    }
    internal bool Add(int t, int duty)
    {
        if (t < 20 || t > 100 || duty < 1 || duty > 100 || Count >= 12 || points.Any(p => p.Temp == t)) return false;
        Selected = points.FindIndex(p => p.Temp > t);
        if (Selected < 0) Selected = Count;
        points.Insert(Selected, new Node(t, duty));
        return true;
    }
    internal bool Split()
    {
        if (Count >= 12) return false;
        var gaps = Enumerable.Range(0, Count-1).Where(i => points[i+1].Temp - points[i].Temp > 1)
            .OrderBy(i => Math.Abs(Selected-i)).ThenByDescending(i => points[i+1].Temp - points[i].Temp);
        foreach (int i in gaps)
        {
            var a = points[i]; var b = points[i+1];
            return Add((a.Temp+b.Temp)/2, (a.Duty+b.Duty)/2);
        }
        if (points[0].Temp > 20) return Add(20, points[0].Duty);
        return Add(100, points[Count-1].Duty);
    }
    internal bool Remove()
    {
        if (Count <= 2) return false;
        points.RemoveAt(Selected);
        Selected = Math.Min(Selected, Count - 1);
        return true;
    }
}

internal sealed class ManualProfiles
{
    internal readonly ManualCurve[] Lines;
    internal readonly bool Writable;
    // A one-shot request from the Rust parent. Never part of a saved curve.
    internal readonly bool Login;
    private string saved;
    internal ManualProfiles(bool demo, string header, bool automatic = false)
    {
        var fields = header.Split(' ');
        if (fields.Length != 7 || fields[0] != "manual2" || fields[1] != (demo ? "demo" : "real")
            || (fields[2] != "ok" && fields[2] != "invalid" && !(automatic && fields[2] == "login")))
            throw new InvalidDataException("多路调速会话不匹配。");
        Login = fields[2] == "login";
        Writable = fields[2] == "ok" || Login;
        Lines = fields.Skip(3).Select(ManualCurve.Decode).ToArray();
        foreach (var line in Lines) line.Automatic=automatic;
        if (Login && Lines.Any(line=>!line.Target.Valid))
            throw new InvalidDataException("登录接管需要四条有效的自动曲线。");
        saved = Encode();
    }
    internal string Encode() { return String.Join(" ", Lines.Select(c => c.Encode())); }
    internal bool Changed { get { return saved != Encode(); } }
    internal void Saved(string s) { saved = s; }
}
