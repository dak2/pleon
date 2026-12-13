def gt_churn(n)
  a = [] #: Array[String]
  i = 0
  while i < n
    a << "garbage#{i}"
    i += 1
  end
  a.size
end

def gs_pair(i)
  ["l#{i}", "r#{i}"]
end

def gs_trip(i)
  ["x#{i}", i, "z#{i}"]
end

def gs_tup(n, s)
  return s.size if n == 0
  sum = 0
  i = 0
  while i < n
    one = "o#{i}"
    gt_churn(1)
    if i.even?
      a, b = gs_pair(i)
      gt_churn(1)
      t = gs_trip(i)
      gt_churn(1)
      sum += a.size + b.size + t[0].size + t[1] + t[2].size
      raise "bad1 #{a} #{b}" unless a == "l#{i}" && b == "r#{i}" && t[2] == "z#{i}"
    else
      pr = gs_pair(i + 1)
      gt_churn(1)
      q = "q#{i}"
      gt_churn(1)
      t2 = gs_trip(i + 2)
      gt_churn(1)
      raise "bad2" unless pr[0] == "l#{i + 1}" && pr[1] == "r#{i + 1}" && q == "q#{i}" && t2[0] == "x#{i + 2}"
      sum += q.size + t2[1]
    end
    raise "bad3" unless one == "o#{i}"
    w = "w#{i}"
    gt_churn(1)
    sum += w.size + s.size
    i += 1
  end
  sum
end

def gs_pre(a, b, n)
  return a if n < 0
  return b if n == 0
  c = "c#{n}"
  gt_churn(1)
  d = a + c
  gt_churn(1)
  e = b + d
  gt_churn(1)
  e + a + b
end

def gs_nest(n)
  out = [] #: Array[String]
  h = {} #: Hash[String, String]
  n.times do |i|
    k = "k#{i}"
    gt_churn(1)
    v = "v#{i}"
    gt_churn(1)
    h[k] = v
    gt_churn(1)
    out << (h[k] || "nil") + k
    x = i > 2 ? "big#{i}" : nil
    gt_churn(1)
    out << x if x
    h.each do |hk, hv|
      j = hk + hv
      gt_churn(1)
      raise "bad4 #{j}" unless j.size >= 4 && hv.start_with?("v")
    end
  end
  out.join(",")
end

puts gs_tup(0, "ab" + "c")
puts gs_tup(9, "ab" + "c")
puts gs_pre("aa" + "1", "bb" + "2", -1)
puts gs_pre("aa" + "1", "bb" + "2", 0)
puts gs_pre("aa" + "1", "bb" + "2", 5)
puts gs_nest(6)
