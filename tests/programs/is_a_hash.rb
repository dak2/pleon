def hash_or_array(c)
  y = c ? [1] : { a: 1 }
  if y.is_a?(Hash)
    y.fetch(:a) + 10
  else
    y.size
  end
end

puts hash_or_array(true)
puts hash_or_array(false)
