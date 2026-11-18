def nil_index_tally(bins, n)
  counts = Array.new(n, 0)
  j = 0
  while j < bins.length
    b = bins[j]
    counts[b] += 1
    j += 1
  end
  counts
end

p nil_index_tally([0, 2, 2, 1], 3)

def nil_key_tally(words)
  counts = { "a" => 0, "b" => 0 }
  i = 0
  while i < words.length
    w = words[i]
    counts[w] += 1
    i += 1
  end
  counts
end

p nil_key_tally(["a", "b", "a"])
