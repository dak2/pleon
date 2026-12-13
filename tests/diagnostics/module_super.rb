module Plus
  def f
    super
  end
end

class Host
  include Plus
end

# Names the defs above, so their errors stay errors.
[:f].size
