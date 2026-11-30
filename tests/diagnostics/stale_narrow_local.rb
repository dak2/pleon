def element_or_write_new
  a = [] #: Array[Integer?]
  a << 1
  a[0] ||= (z = 5)
  p z
end

# Names the defs above, so their errors stay errors.
[:element_or_write_new].size
