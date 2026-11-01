module Describable
  def describe
    "#{label} (#{size})"
  end

  def label
    "thing"
  end

  def size
    0
  end
end
