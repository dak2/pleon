class GsBox
  def initialize(v)
    @v = v
    @s = "s#{v}"
  end
  def v = @v
  def s = @s
end

def gs_mk(i)
  GsBox.new(i)
end

def gs_churn(n)
  a = [] #: Array[String]
  i = 0
  while i < n
    a << "garbage#{i}"
    i += 1
  end
  a.size
end

def gs_chk(b, want)
  raise "bad #{b.v} #{b.s} want #{want}" unless b.v == want && b.s == "s#{want}"
  b.v
end

def gs_arms(k, n)
  keep = gs_mk(1000 + k)
  sum = 0
  i = 0
  while i < n
    case i % 5
    when 0
      a = gs_mk(i); gs_churn(2); b = gs_mk(i + 1); gs_churn(2)
      sum += gs_chk(a, i) + gs_chk(b, i + 1)
    when 1
      c = gs_mk(i * 2); gs_churn(2); sum += gs_chk(c, i * 2)
      d = gs_mk(i * 3); gs_churn(2); sum += gs_chk(d, i * 3) + gs_chk(keep, 1000 + k)
    when 2
      e = gs_mk(i); f = gs_mk(i + 7); g = gs_mk(i + 9); gs_churn(2)
      sum += gs_chk(g, i + 9); gs_churn(1); sum += gs_chk(f, i + 7); gs_churn(1); sum += gs_chk(e, i)
    when 3
      h = gs_mk(i)
      j = 0
      while j < 3
        t = gs_mk(j); gs_churn(1); sum += gs_chk(t, j) + gs_chk(h, i)
        j += 1
      end
    else
      x = i.odd? ? gs_mk(i) : gs_mk(i + 100)
      gs_churn(2)
      y = i > 10 ? x : gs_mk(5)
      gs_churn(2)
      sum += x.v + y.v
      gs_chk(y, y.v)
    end
    i += 1
  end
  sum + gs_chk(keep, 1000 + k)
end

def gs_resc(n)
  sum = 0
  i = 0
  while i < n
    a = gs_mk(i)
    begin
      b = gs_mk(i + 1)
      gs_churn(1)
      raise ArgumentError, "boom#{i}" if i % 3 == 0
      c = gs_mk(i + 2)
      gs_churn(1)
      sum += gs_chk(b, i + 1) + gs_chk(c, i + 2)
    rescue ArgumentError => e
      d = gs_mk(i + 3)
      gs_churn(2)
      sum += e.message.size + gs_chk(d, i + 3) + gs_chk(a, i)
    ensure
      z = gs_mk(i + 4); gs_churn(1); sum += gs_chk(z, i + 4) + gs_chk(a, i)
    end
    i += 1
  end
  sum
end

def gs_blocks(n)
  sum = 0
  outer = gs_mk(77)
  n.times do |i|
    p1 = gs_mk(i)
    gs_churn(1)
    [1, 2, 3].each do |q|
      p2 = gs_mk(i + q)
      gs_churn(1)
      sum += gs_chk(p1, i) + gs_chk(p2, i + q) + gs_chk(outer, 77)
    end
    p3 = gs_mk(i * 5)
    gs_churn(1)
    sum += gs_chk(p3, i * 5)
  end
  sum
end

def gs_swap(n)
  a = gs_mk(1)
  b = gs_mk(2)
  i = 0
  while i < n
    t = a
    a = b
    b = t
    gs_churn(1)
    c = gs_mk(i)
    gs_churn(1)
    a = c if i % 4 == 3
    i += 1
  end
  a.v * 1000 + b.v
end

def gs_early(x, s)
  return 0 if x < 0
  a = gs_mk(x); gs_churn(1)
  r = gs_chk(a, x) + s.size
  b = gs_mk(x + 1); gs_churn(1)
  r + gs_chk(b, x + 1) + s.size
end

puts gs_arms(3, 40)
puts gs_resc(20)
puts gs_blocks(8)
puts gs_swap(23)
puts gs_early(-1, "abc") + gs_early(5, "abcd" + "e")
