class Pad
  def to_s(pad) = "P" * pad
end

def scan_a(x)
  [x, 7].min + x.to_s(16).size + x[1..3] + [x * 1.5, 40.0].max.to_i
end
