class Fill
  def to_s(pad) = "F" * pad
end

def scan_b(x)
  [x, 7].min + x.to_s(16).size + x[1...3] + [x * 1.5, 40.0].max.to_i
end
