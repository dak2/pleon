def bru_m
  [1].each do |x|
    raise "a #{x}"
  rescue
    raise "b"
  end
end

bru_m
