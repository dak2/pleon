def label(b)
  if b
    [1]
  else
    ["s"]
  end
end

# Names the defs above, so their errors stay errors.
[:label].size
