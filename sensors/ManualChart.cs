using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;

// Coordinates are exclusively on the UI thread. There is no engine reference
// or device callback in the editor, even during mouse capture.
internal sealed class ManualChart : Control
{
    internal event Action Edited;
    internal ManualCurve Curve { get; private set; }
    private bool drag;
    private int input=-1, target=-1;
    internal void Tracking(int temperatureTenths,int duty)
    {
        if(input==temperatureTenths && target==duty)return;
        input=temperatureTenths;
        target=duty;
        Invalidate();
    }
    private float ScaleFactor { get { return Math.Max(.65f,Width / 544f); } }
    private RectangleF Area
    {
        get
        {
            float s = ScaleFactor;
            return new RectangleF(49*s,13*s,Width-72*s,Height-44*s);
        }
    }
    private static readonly Color Teal = Color.FromArgb(0,128,113);
    private static readonly Color Muted = Color.FromArgb(82,107,111);
    private static readonly Color Aqua = Color.FromArgb(0,179,157);

    internal ManualChart()
    {
        SetStyle(ControlStyles.Selectable | ControlStyles.OptimizedDoubleBuffer |
            ControlStyles.AllPaintingInWmPaint | ControlStyles.UserPaint | ControlStyles.ResizeRedraw, true);
        BackColor=Color.White;
        Cursor=Cursors.Cross;
        TabStop=true;
        AccessibleRole=AccessibleRole.Chart;
        AccessibleDescription="左右键选择节点，上下键调整占空比。同时按 Shift 和左右键调整温度。空白处单击加点，右键删除。";
    }
    internal void Bind(ManualCurve line)
    {
        Capture=false;
        drag=false;
        Curve=line;
        Invalidate();
    }
    private PointF Pixel(int t,int d)
    {
        var a=Area;
        return new PointF(a.Left+a.Width*(t-20)/80f,a.Bottom-a.Height*d/100f);
    }
    private PointF Pixel(int i) { var p=Curve[i]; return Pixel(p.Temp,p.Duty); }
    private ManualCurve.Node Node(int x,int y)
    {
        var a=Area;
        return new ManualCurve.Node(Math.Max(20, Math.Min(100, (int)Math.Round(20+(x-a.Left)*80/a.Width))),
            Math.Max(1, Math.Min(100,(int)Math.Round((a.Bottom-y)*100/a.Height))));
    }
    private int Hit(int x,int y)
    {
        float best=13*ScaleFactor;
        best*=best;
        int found=-1;
        for(int i=0;i<Curve.Count;i++)
        {
            var p=Pixel(i);
            float dist=(p.X-x)*(p.X-x)+(p.Y-y)*(p.Y-y);
            if(dist<=best) { found=i;best=dist; }
        }
        return found;
    }
    private void UpdatePoint()
    {
        Invalidate();
        if (Edited!=null) Edited();
    }

    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        if(Curve==null || !Enabled) return;
        Focus();
        int hit=Hit(e.X,e.Y);
        if(e.Button==MouseButtons.Right)
        {
            if(hit>=0) { Curve.Select(hit);Curve.Remove();UpdatePoint(); }
            return;
        }
        if(e.Button!=MouseButtons.Left) return;
        if(hit>=0) Curve.Select(hit);
        else
        {
            if(!Area.Contains(e.X,e.Y)) return;
            var node=Node(e.X,e.Y);
            if(!Curve.Add(node.Temp,node.Duty)) return;
        }
        lastDown=e.Location;
        moved=false;
        Capture=true;
        drag=true;
        UpdatePoint();
    }
    private Point lastDown;
    private bool moved;
    private void DragPoint(MouseEventArgs e)
    {
        if(!Enabled || !drag || !Capture || Curve==null) return;
        if(!moved && Math.Abs(lastDown.X-e.X)<2 && Math.Abs(lastDown.Y-e.Y)<2) return;
        moved=true;
        var n=Node(e.X,e.Y);
        Curve.Move(n.Temp,n.Duty);
        UpdatePoint();
    }
    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        if(drag) DragPoint(e);
        else if(Curve!=null) Cursor=Hit(e.X,e.Y)>=0?Cursors.Hand:Cursors.Cross;
    }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        if(e.Button==MouseButtons.Left)
        {
            DragPoint(e);
            drag=false;Capture=false;
        }
        base.OnMouseUp(e);
    }
    protected override void OnMouseCaptureChanged(EventArgs e)
    {
        if(!Capture) drag=false;
        base.OnMouseCaptureChanged(e);
    }
    protected override bool IsInputKey(Keys k)
    {
        var key=k & Keys.KeyCode;
        return key==Keys.Left || key==Keys.Right || key==Keys.Up || key==Keys.Down || base.IsInputKey(k);
    }
    protected override void OnKeyDown(KeyEventArgs e)
    {
        base.OnKeyDown(e);
        if(Curve==null) return;
        var p=Curve.Active;
        int delta=e.KeyCode==Keys.Left || e.KeyCode==Keys.Down ? -1:1;
        switch(e.KeyCode)
        {
            case Keys.Left: case Keys.Right:
                if(e.Shift) Curve.Move(p.Temp+delta,p.Duty);
                else Curve.Select(Math.Max(0,Math.Min(Curve.Count-1,Curve.Selected+delta)));
                break;
            case Keys.Up: case Keys.Down: Curve.Move(p.Temp,p.Duty+delta);break;
            case Keys.Insert: Curve.Split();break;
            case Keys.Delete: Curve.Remove();break;
            default: return;
        }
        e.Handled=e.SuppressKeyPress=true;
        UpdatePoint();
    }
    protected override void OnGotFocus(EventArgs e){base.OnGotFocus(e);Invalidate();}
    protected override void OnLostFocus(EventArgs e){base.OnLostFocus(e);Invalidate();}
    protected override void OnPaint(PaintEventArgs e)
    {
        if(Curve==null) return;
        var g=e.Graphics;
        g.SmoothingMode=SmoothingMode.AntiAlias;
        var a=Area;
        float s=ScaleFactor;
        using(var grid=new Pen(Color.FromArgb(224,234,234),Math.Max(1,s*.75f)))
        using(var line=new Pen(Teal,2.4f*s){LineJoin=LineJoin.Round})
        using(var dash=new Pen(Color.FromArgb(185,114,36),1.45f*s){DashStyle=DashStyle.Dash})
        using(var guide=new Pen(Color.FromArgb(120,Aqua),s){DashStyle=DashStyle.Dot})
        using(var shade=new LinearGradientBrush(a,Color.FromArgb(51,Aqua),Color.FromArgb(3,Aqua),90f))
        using(var floor=new SolidBrush(Color.FromArgb(14,201,133,49)))
        using(var brush=new SolidBrush(Teal))
        using(var light=new SolidBrush(Color.FromArgb(45,Aqua)))
        using(var ink=new SolidBrush(Muted))
        using(var txt=new StringFormat {LineAlignment=StringAlignment.Center,Alignment=StringAlignment.Far})
        {
            float low=Pixel(20,Curve.Minimum).Y;
            if(low<a.Bottom) g.FillRectangle(floor,a.Left,low,a.Width,a.Bottom-low);
            for(int d=0;d<=100;d+=20)
            {
                float y=Pixel(20,d).Y;
                g.DrawLine(grid,a.Left,y,a.Right,y);
                g.DrawString(d+"%",Font,ink,new PointF(a.Left-7*s,y),txt);
            }
            txt.Alignment=StringAlignment.Center;
            for(int t=20;t<=100;t+=10)
            {
                float x=Pixel(t,0).X;
                g.DrawLine(grid,x,a.Top,x,a.Bottom);
                if(t%20==0) g.DrawString(t+" °C",Font,ink,new PointF(x,a.Bottom+16*s),txt);
            }
            var poly=new PointF[Curve.Count+2];
            for(int i=0;i<Curve.Count;i++) poly[i]=Pixel(i);
            poly[Curve.Count]=new PointF(poly[Curve.Count-1].X,a.Bottom);
            poly[Curve.Count+1]=new PointF(poly[0].X,a.Bottom);
            g.FillPolygon(shade,poly);
            g.DrawLine(dash,a.Left,low,a.Right,low);
            var selected=Pixel(Curve.Selected);
            g.DrawLine(guide,selected.X,a.Top,selected.X,a.Bottom);
            for(int i=1;i<Curve.Count;i++)g.DrawLine(line,poly[i-1],poly[i]);
            if(Curve.Automatic)
            {
                // Endpoints are held by the controller outside the first and
                // last nodes. Show these edges as well as the editable span.
                g.DrawLine(line,a.Left,poly[0].Y,poly[0].X,poly[0].Y);
                var end=poly[Curve.Count-1];
                g.DrawLine(line,end.X,end.Y,a.Right,end.Y);
            }
            for(int k=0;k<Curve.Count;k++)
            {
                int i=(k+1+Curve.Selected)%Curve.Count;
                var p=poly[i];
                bool chosen=i==Curve.Selected;
                float r=(chosen?6.5f:4.5f)*s;
                if(chosen) g.FillEllipse(light,p.X-12*s,p.Y-12*s,24*s,24*s);
                g.FillEllipse(chosen?brush:Brushes.White,p.X-r,p.Y-r,r*2,r*2);
                g.DrawEllipse(line,p.X-r,p.Y-r,r*2,r*2);
                if(chosen)g.FillEllipse(Brushes.White,p.X-2.2f*s,p.Y-2.2f*s,4.4f*s,4.4f*s);
            }
            if(Curve.Automatic && input>=50 && target>=1)
            {
                float x=a.Left+a.Width*(Math.Max(200,Math.Min(1000,input))-200)/800f;
                float y=Pixel(20,target).Y;
                var accent=Color.FromArgb(218,101,19);
                using(var indicator=new Pen(accent,s*1.5f){DashStyle=DashStyle.Dash})
                using(var spot=new SolidBrush(accent))
                {
                    g.DrawLine(indicator,x,a.Top,x,a.Bottom);
                    g.DrawLine(indicator,a.Left,y,x,y);
                    g.FillEllipse(Brushes.White,x-6*s,y-6*s,12*s,12*s);
                    g.FillEllipse(spot,x-4.5f*s,y-4.5f*s,9*s,9*s);
                }
            }
        }
        if (Focused && ShowFocusCues) ControlPaint.DrawFocusRectangle(g,ClientRectangle);
    }
}
