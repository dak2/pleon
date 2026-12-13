words = ["x", "42abc", " -7"]
puts (words[5] || 12).to_i + 1
puts (words[0] || 12).to_i
puts (words[1] || 12).to_i
puts (words[2] || 12).to_i
mixed = words[5] || 3
puts mixed.to_i * 2
nums = ["99999999999999999999x", "1_000", "+5"]
puts (nums[0] || 12).to_i
puts (nums[0] || 12).to_i + 1
puts (nums[1] || 12).to_i
puts (nums[2] || 12).to_i
