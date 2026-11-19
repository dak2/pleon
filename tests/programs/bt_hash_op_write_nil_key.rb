def nil_key_bump(h, k)
  h[k] += 1
end

nil_key_bump({ "a" => 1 }, nil)
